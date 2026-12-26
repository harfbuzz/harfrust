//! Host for fonts that carry their own WebAssembly shaping engine.
//!
//! A font with a `Wasm` table is shaped by the module in that table, using
//! the same host interface as HarfBuzz's optional WebAssembly shaper. See
//! `harfbuzz/docs/wasm-shaper.md` for the protocol.
//!
//! The implementation uses [`wasmi`], a pure Rust interpreter that builds
//! for `no_std` targets, so a HarfRust build with an embedded WebAssembly
//! shaper can itself be compiled to `wasm32-unknown-unknown`.
//!
//! Explicit lifetimes on the host import functions are needed because they
//! are passed as function items; clippy cannot see that through `func_wrap`.
#![allow(clippy::needless_lifetimes, clippy::elidable_lifetime_names)]

pub(crate) mod allocator;

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
#[cfg(all(feature = "std", debug_assertions))]
use alloc::string::String;
use alloc::vec::Vec;
#[cfg(all(feature = "std", debug_assertions))]
use core::fmt::Write as _;
#[cfg(not(feature = "std"))]
#[allow(unused_imports)]
use core_maths::CoreFloat as _;

use read_fonts::model::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use read_fonts::model::{Font as ModelFont, Kind, Source};
use read_fonts::types::{F2Dot14, GlyphId, Tag as RawTag};
use read_fonts::{FontRef, TableProvider};
use wasmi::{
    Caller, Engine, Extern, ExternType, Linker, Memory, Module, Store, TypedFunc, ValType,
};

use crate::wasm::allocator::{free_field, host_alloc, store_alloc, Heap};
use crate::{
    Buffer, Direction, Feature, GlyphInfo, GlyphPosition, Scale, Script, ShapeError, ShapeOptions,
    Shaper, ShaperFont, Tag,
};

const WASM_TAG: Tag = Tag::new(b"Wasm");
const BUFFER_TOKEN: u32 = 1;
const ROOT_FACE_TOKEN: u32 = 1;
const ROOT_FONT_TOKEN: u32 = 1;

const DIRECTION_INVALID: u32 = 0;
const DIRECTION_LTR: u32 = 4;
const DIRECTION_RTL: u32 = 5;
const DIRECTION_TTB: u32 = 6;
const DIRECTION_BTT: u32 = 7;

const GLYPH_INFO_SIZE: u32 = 20;
const GLYPH_POSITION_SIZE: u32 = 20;
const FEATURE_SIZE: u32 = 16;
const OUTLINE_POINT_SIZE: u32 = 12;

const MOVE_TO: u32 = 0;
const LINE_TO: u32 = 1;
const QUADRATIC_TO: u32 = 2;
const CUBIC_TO: u32 = 3;

// What a font's module may use for one `shape` call. The policy is the one in
// HarfBuzz's WebAssembly shaper (`hb-limits.hh`), in this engine's units. A
// call that goes over fails with `ShapeError::WasmShapingFailed`.

/// Fuel for a call: this much, plus [`FUEL_PER_ITEM`] for each item in the
/// buffer. It covers the module's start function, `shape_plan_create` and
/// `shape`; the first two run on the call that makes the instance.
const FUEL_MIN: u64 = 1 << 27;
/// wasmi charges 1.1 to 1.4 times as much fuel as wasm-micro-runtime counts
/// instructions for the same module, so this is HarfBuzz's 2^22 times one
/// and a half.
const FUEL_PER_ITEM: u64 = 3 << 21;

/// Memory for a call, in bytes: this much, plus [`MEMORY_FONT_FACTOR`] times
/// the size of the font, plus [`MEMORY_BUFFER_FACTOR`] times the size of the
/// buffer's contents. The data of the faces and fonts a module creates, which
/// the host holds, counts against the same allowance. An instance keeps the
/// memory its earlier calls grew, so this is only ever raised for it.
const MEMORY_MIN: u64 = 32 << 20;
const MEMORY_FONT_FACTOR: u64 = 2;
const MEMORY_BUFFER_FACTOR: u64 = 128;

/// Faces and fonts a module may create in a call.
const MAX_OBJECTS: usize = 256;

/// What calling a host function costs a module in fuel, before any work
/// that grows with a size. See [`charge`].
const CALL_COST: u64 = 64;

/// A compiled module, or a marker saying the font's module cannot run.
pub(crate) enum WasmModuleSlot {
    Compiled {
        engine: Engine,
        module: Module,
        /// The instance the last call left for the next one.
        plan: Box<PlanCache>,
    },
    Unavailable,
}

/// Returns the bytes of the font's `Wasm` table, if it has one that can be
/// read.
fn wasm_table_data<'a>(font: &'a ModelFont) -> Option<&'a [u8]> {
    let (Source::Blob(blob), Kind::Sfnt(_, index)) = (font.source(), font.kind()) else {
        return None;
    };
    let font_ref = FontRef::from_index(blob, index).ok()?;
    font_ref.table_data(WASM_TAG).map(|data| data.as_bytes())
}

fn compile_slot(font: &ModelFont) -> WasmModuleSlot {
    let Some(bytes) = wasm_table_data(font) else {
        return WasmModuleSlot::Unavailable;
    };
    // Fuel is what stops a module that does not stop by itself.
    let mut config = wasmi::Config::default();
    config.consume_fuel(true);
    let engine = Engine::new(&config);
    match Module::new(&engine, bytes) {
        Ok(module) if can_run(&module) => WasmModuleSlot::Compiled {
            engine,
            module,
            plan: Box::new(PlanCache::new()),
        },
        _ => WasmModuleSlot::Unavailable,
    }
}

/// Whether the host has everything it needs before any guest code runs.
///
/// The ABI calls for a `shape` export with five `i32` arguments and an `i32`
/// result, and an exported `memory` for the buffer contents to travel
/// through. The host also provides no imports but functions, so a module that
/// asks for a memory, table or global is one that cannot be linked.
///
/// What this turns down leaves the font to the OpenType shaper without
/// running the module at all. Everything that fails after this point has run
/// guest code, and fails the shaping instead.
fn can_run(module: &Module) -> bool {
    let has_shape = matches!(
        module.get_export("shape"),
        Some(ExternType::Func(ty))
            if ty.params() == [ValType::I32; 5] && ty.results() == [ValType::I32]
    );
    let has_memory = matches!(module.get_export("memory"), Some(ExternType::Memory(_)));
    let linkable = module
        .imports()
        .all(|import| matches!(import.ty(), ExternType::Func(_)));
    has_shape && has_memory && linkable
}

/// Shapes with the font's WebAssembly module.
///
/// Returns `None` when the font has no usable `Wasm` table, so the caller
/// can fall back to the OpenType shaper.
pub(crate) fn shape<'a, 'b, 'c>(
    font: &'a ShaperFont<'b, 'c>,
    buffer: &'a mut Buffer,
    options: &ShapeOptions<'_>,
) -> Option<Result<(), ShapeError>> {
    let model: &ModelFont = font;
    let cache = crate::shaper_font::layout_cache(model)?;
    let slot = cache.wasm.get_or_init(|| compile_slot(model));
    match slot {
        WasmModuleSlot::Unavailable => None,
        WasmModuleSlot::Compiled {
            engine,
            module,
            plan,
        } => {
            buffer.enter();
            let result = run(engine, module, plan, font, buffer, options);
            buffer.leave();
            match result {
                Ok(Some(())) => Some(Ok(())),
                Ok(None) => None,
                Err(error) => Some(Err(error)),
            }
        }
    }
}

/// A face created by the guest from a blob.
struct WasmFace {
    /// The face's font. The fonts the guest creates from it share the data
    /// and the parsed tables, so a copy of the font file is never made.
    font: ModelFont,
    /// The bytes of the blob the host holds for it.
    bytes: u64,
}

/// A font created by the guest from a face.
struct WasmFontEntry {
    face: u32,
    font: ModelFont,
    x_scale: i32,
    y_scale: i32,
}

/// What the host answers the guest's questions about the root font from.
///
/// The font's data is a clone of the caller's, which shares the font's own
/// caches, so holding it costs a reference count and no copy of the file. The
/// scale is the one the caller set, which is why it is copied here rather
/// than read from the font again.
///
/// A host cannot hold anything that borrows the caller: the instance it lives
/// in is kept in the font's cache. That is also why a font that sets
/// [`FontFuncs`](crate::FontFuncs) has those callbacks ignored here: the host
/// functions wasmi installs must be `'static`, so an instance cannot hold a
/// reference the caller lends it. `docs/wasm-shaper.md` notes the difference
/// from HarfBuzz, which passes the font itself and so keeps them.
#[derive(Clone)]
struct Root {
    font: ModelFont,
    scale: Scale,
}

impl Root {
    fn font(&self) -> &ModelFont {
        &self.font
    }

    fn scale(&self) -> Scale {
        self.scale
    }

    /// Runs `f` with the shaping font the guest's queries are answered from.
    fn with_shaper<T>(&self, f: impl FnOnce(&ShaperFont<'_, '_>) -> T) -> T {
        let mut shaper = ShaperFont::new(&self.font);
        shaper.set_scale_value(self.scale);
        f(&shaper)
    }
}

/// The host state visible to guest imports.
struct Host {
    /// The root font, while a call runs. It is `None` in between: the cache
    /// that holds an instance lives in the font, so a font left in the
    /// instance would keep the font alive for as long as the font keeps the
    /// instance.
    root: Option<Root>,
    point_size: Option<f32>,
    /// The buffer this call shapes, while it runs. A module that asks about
    /// the buffer before the call starts finds none, as it does in HarfBuzz,
    /// which registers the buffer after it has the plan.
    buffer: Option<Buffer>,
    /// Faces and fonts the guest created, by the token it names them with. A
    /// token is not used again once the guest has destroyed what it named.
    faces: BTreeMap<u32, WasmFace>,
    fonts: BTreeMap<u32, WasmFontEntry>,
    /// The token the next face or font is given.
    next_token: u32,
    memory: Option<Memory>,
    /// Blocks the host has taken from the guest's memory for its own use.
    heap: Heap,
    /// The memory the module may use, in bytes.
    max_memory: u64,
    /// How much of it is in faces that the module created. Fonts share their
    /// face's data, so they add nothing.
    object_bytes: u64,
    limits: wasmi::StoreLimits,
}

impl Host {
    fn new(max_memory: u64) -> Self {
        Self {
            root: None,
            point_size: None,
            buffer: None,
            faces: BTreeMap::new(),
            fonts: BTreeMap::new(),
            next_token: ROOT_FACE_TOKEN,
            memory: None,
            heap: Heap::default(),
            max_memory,
            object_bytes: 0,
            limits: limits(max_memory),
        }
    }

    /// Puts this call's root font in the host.
    ///
    /// The allowance only ever grows: an instance keeps the memory earlier
    /// calls took, so a call with a smaller buffer must not be refused the
    /// room the memory already has.
    fn begin_call(&mut self, root: Root, point_size: Option<f32>, max_memory: u64) {
        self.root = Some(root);
        self.point_size = point_size;
        if max_memory > self.max_memory {
            self.max_memory = max_memory;
            self.limits = limits(max_memory);
        }
    }

    /// Takes the call's font and buffer back out, leaving nothing of the
    /// caller in the host.
    fn end_call(&mut self) -> Buffer {
        self.root = None;
        self.buffer.take().unwrap_or_default()
    }

    /// Whether the module may create one more face or font.
    fn can_create_object(&self) -> bool {
        self.faces.len() + self.fonts.len() < MAX_OBJECTS && self.next_token < u32::MAX
    }

    /// The token for a face or font the guest is creating.
    fn new_token(&mut self) -> u32 {
        self.next_token += 1;
        self.next_token
    }

    /// Whether the module may create one more face, with this much data for
    /// the host to hold.
    fn can_create(&self, bytes: u64) -> bool {
        self.can_create_object() && bytes <= self.max_memory.saturating_sub(self.object_bytes)
    }
}

/// The limits a store's memory, tables and instances are held to.
fn limits(max_memory: u64) -> wasmi::StoreLimits {
    wasmi::StoreLimitsBuilder::new()
        .memory_size(usize::try_from(max_memory).unwrap_or(usize::MAX))
        .table_elements(1 << 16)
        .instances(1)
        .memories(1)
        .tables(4)
        .build()
}

/// The instance a font's module last used, waiting for the next call.
///
/// A call takes the instance and leaves it again when it is done. Two calls
/// at once on one font therefore do not share guest state: the second finds
/// the cache empty, makes an instance of its own and drops it afterwards,
/// which is what HarfBuzz does when it cannot get the face's plan.
pub(crate) struct PlanCache(PlanLock);

#[cfg(feature = "std")]
type PlanLock = std::sync::Mutex<Option<Instance>>;
#[cfg(not(feature = "std"))]
type PlanLock = spin::Mutex<Option<Instance>>;

impl PlanCache {
    const fn new() -> Self {
        Self(PlanLock::new(None))
    }

    /// Takes the instance, if no other call has it.
    fn take(&self) -> Option<Instance> {
        #[cfg(feature = "std")]
        let plan = match self.0.lock() {
            Ok(mut plan) => plan.take(),
            // A panic unwound through a call, so what the guest left behind
            // is not known to be sound: it is not handed out again.
            Err(_) => None,
        };
        #[cfg(not(feature = "std"))]
        let plan = self.0.lock().take();
        plan
    }

    /// Leaves an instance for the next call.
    fn put(&self, instance: Instance) {
        #[cfg(feature = "std")]
        if let Ok(mut plan) = self.0.lock() {
            *plan = Some(instance);
        }
        #[cfg(not(feature = "std"))]
        {
            *self.0.lock() = Some(instance);
        }
    }
}

/// A module instance, and the exports a call into it uses.
struct Instance {
    store: Store<Host>,
    shape: TypedFunc<(i32, i32, i32, i32, i32), i32>,
    /// What `shape_plan_create` returned, or 0 if the module has no such
    /// export. It was made once, when the instance was, and is what every
    /// `shape` call is given.
    plan_token: i32,
}

impl Instance {
    /// Shapes one buffer with the module.
    ///
    /// The buffer goes into the instance for the call and comes back out
    /// however the call ends, so a failure still returns what the guest left
    /// in it. `features` is the count and size of the feature array, which
    /// [`run`] checks against the guest's ABI before any guest code starts.
    fn shape(
        &mut self,
        root: Root,
        buffer: &mut Buffer,
        options: &ShapeOptions<'_>,
        features: (u32, u32),
        max_memory: u64,
        fuel: u64,
    ) -> Result<(), ShapeError> {
        {
            let host = self.store.data_mut();
            host.begin_call(root, options.point_size, max_memory);
            host.buffer = Some(core::mem::take(buffer));
        }
        // Fuel is for one call, so every call is given its own.
        let result = match self.store.set_fuel(fuel) {
            Ok(()) => self.call(options, features),
            Err(_) => Err(ShapeError::WasmShapingFailed),
        };
        *buffer = self.store.data_mut().end_call();
        result?;
        // What the module produced is a glyph buffer, whatever the caller
        // gave it.
        buffer.content_type = Some(crate::ContentType::Glyphs);
        for info in buffer.info.iter_mut().take(buffer.len) {
            info.mask &= !crate::GlyphFlags::DEFINED_BITS;
        }
        buffer.unsafe_to_break(None, None);
        Ok(())
    }

    /// Writes the features into the guest's memory and calls `shape`.
    fn call(&mut self, options: &ShapeOptions<'_>, features: (u32, u32)) -> Result<(), ShapeError> {
        let (feature_count, feature_bytes) = features;
        let Some(memory) = self.store.data().memory else {
            return Err(ShapeError::WasmShapingFailed);
        };
        let mut features_ptr: i32 = 0;
        if feature_count != 0 {
            let Some(ptr) = store_alloc(&mut self.store, memory, feature_bytes, 4) else {
                return Err(ShapeError::WasmShapingFailed);
            };
            features_ptr = ptr as i32;
            for (index, feature) in options.features.iter().enumerate() {
                let base = ptr + index as u32 * FEATURE_SIZE;
                let tag = u32::from_be_bytes(feature.tag.to_be_bytes());
                let Some(()) = write_u32(&mut self.store, memory, base, tag) else {
                    return Err(ShapeError::WasmShapingFailed);
                };
                let Some(()) = write_u32(&mut self.store, memory, base + 4, feature.value) else {
                    return Err(ShapeError::WasmShapingFailed);
                };
                let Some(()) = write_u32(&mut self.store, memory, base + 8, feature.start) else {
                    return Err(ShapeError::WasmShapingFailed);
                };
                let Some(()) = write_u32(&mut self.store, memory, base + 12, feature.end) else {
                    return Err(ShapeError::WasmShapingFailed);
                };
            }
        }

        let status = self.shape.call(
            &mut self.store,
            (
                self.plan_token,
                ROOT_FONT_TOKEN as i32,
                BUFFER_TOKEN as i32,
                features_ptr,
                feature_count as i32,
            ),
        );
        // The block the features went in is the host's, and the instance
        // outlives the call: it goes back on the heap for the next one to
        // reuse, as HarfBuzz frees the block it copied them to.
        if features_ptr != 0 {
            self.store.data_mut().heap.free(features_ptr as u32);
        }
        match status {
            Ok(status) if status != 0 => Ok(()),
            // A module that traps, or that says it could not shape, has run:
            // the buffer is the guest's now, not OpenType's.
            _ => Err(ShapeError::WasmShapingFailed),
        }
    }
}

/// Makes an instance of the module, with `host` as its state, and calls
/// `shape_plan_create` if the module exports it.
///
/// `None` says the host cannot link or fund the module, which leaves the font
/// to the OpenType shaper. Anything after that has run guest code, and fails
/// the shaping instead.
fn instantiate(
    engine: &Engine,
    module: &Module,
    host: Host,
    fuel: u64,
) -> Result<Option<Instance>, ShapeError> {
    let mut store = Store::new(engine, host);
    store.limiter(|host| &mut host.limits);
    // The start function, if there is one, runs on this fuel, and so does
    // `shape_plan_create`: both happen once, as the instance is made.
    if store.set_fuel(fuel).is_err() {
        return Ok(None);
    }
    let mut linker: Linker<Host> = Linker::new(engine);
    if define_links(&mut linker, module).is_err() {
        return Ok(None);
    }
    // `instantiate_and_start` also runs the module's start function, so a
    // failure here has run guest code, and fails the shaping rather than
    // leaving the buffer to OpenType.
    let Ok(instance) = linker.instantiate_and_start(&mut store, module) else {
        return Err(ShapeError::WasmShapingFailed);
    };

    let Some(memory) = instance
        .get_export(&store, "memory")
        .and_then(Extern::into_memory)
    else {
        return Err(ShapeError::WasmShapingFailed);
    };
    store.data_mut().memory = Some(memory);

    let Ok(shape) = instance.get_typed_func::<(i32, i32, i32, i32, i32), i32>(&store, "shape")
    else {
        return Err(ShapeError::WasmShapingFailed);
    };

    // A module that exports `shape_plan_create` is called, and a failure
    // there fails the shaping: its result is the plan its `shape` expects.
    let plan_token = if instance.get_func(&store, "shape_plan_create").is_some() {
        let Ok(func) = instance.get_typed_func::<i32, i32>(&store, "shape_plan_create") else {
            return Err(ShapeError::WasmShapingFailed);
        };
        match func.call(&mut store, ROOT_FACE_TOKEN as i32) {
            Ok(token) => token,
            Err(_) => return Err(ShapeError::WasmShapingFailed),
        }
    } else {
        0
    };

    Ok(Some(Instance {
        store,
        shape,
        plan_token,
    }))
}

/// Runs the module for one `shape` call.
///
/// The instance a call leaves serves the next one, as the instance HarfBuzz
/// keeps on the face does: the guest's linear memory, the pages the host took
/// from it, its globals and what `shape_plan_create` returned all survive
/// between calls. A module therefore pays for starting up once rather than on
/// every buffer. What a call that fails leaves is not kept, since the host
/// cannot vouch for a guest that trapped.
fn run<'a, 'b, 'c>(
    engine: &Engine,
    module: &Module,
    plan: &PlanCache,
    font: &'a ShaperFont<'b, 'c>,
    buffer: &'a mut Buffer,
    options: &ShapeOptions<'_>,
) -> Result<Option<()>, ShapeError> {
    // The feature array is measured before any guest code runs: the module's
    // start function and `shape_plan_create` come first, and a count the
    // guest's ABI cannot hold fails the shaping rather than starting it.
    let features =
        feature_array_size(options.features.len()).ok_or(ShapeError::WasmShapingFailed)?;
    let items = buffer.len as u64;
    let max_memory = MEMORY_MIN
        .saturating_add(MEMORY_FONT_FACTOR.saturating_mul(font_data_len(font)))
        .saturating_add(
            MEMORY_BUFFER_FACTOR
                .saturating_mul(u64::from(GLYPH_INFO_SIZE + GLYPH_POSITION_SIZE))
                .saturating_mul(items),
        );
    let fuel = FUEL_MIN.saturating_add(FUEL_PER_ITEM.saturating_mul(items));

    let root = Root {
        font: ModelFont::clone(font),
        scale: font.scale(),
    };
    let mut instance = if let Some(instance) = plan.take() {
        instance
    } else {
        let mut host = Host::new(max_memory);
        // The font goes in first: `shape_plan_create` may ask about it.
        host.begin_call(root.clone(), options.point_size, max_memory);
        match instantiate(engine, module, host, fuel)? {
            Some(instance) => instance,
            None => return Ok(None),
        }
    };
    instance.shape(root, buffer, options, features, max_memory, fuel)?;
    plan.put(instance);
    Ok(Some(()))
}

type KnownImport = (&'static str, &'static str);

const KNOWN_IMPORTS: &[KnownImport] = &[
    ("env", "script_get_horizontal_direction"),
    ("env", "blob_free"),
    ("env", "buffer_contents_realloc"),
    ("env", "buffer_contents_free"),
    ("env", "buffer_copy_contents"),
    ("env", "buffer_set_contents"),
    ("env", "buffer_get_direction"),
    ("env", "buffer_get_script"),
    ("env", "buffer_reverse"),
    ("env", "buffer_reverse_clusters"),
    ("env", "face_create"),
    ("env", "face_copy_table"),
    ("env", "face_get_upem"),
    ("env", "face_destroy"),
    ("env", "font_create"),
    ("env", "font_destroy"),
    ("env", "font_get_face"),
    ("env", "font_get_scale"),
    ("env", "font_get_glyph"),
    ("env", "font_get_glyph_h_advance"),
    ("env", "font_get_glyph_v_advance"),
    ("env", "font_get_glyph_extents"),
    ("env", "font_glyph_to_string"),
    ("env", "font_copy_glyph_outline"),
    ("env", "coords_free"),
    ("env", "font_copy_coords"),
    ("env", "font_set_coords"),
    ("env", "glyph_outline_free"),
    ("env", "shape_with"),
    ("env", "feature_copy_contents"),
    ("env", "features_free"),
    ("env", "debugprint"),
    ("env", "debugprint1"),
    ("env", "debugprint2"),
    ("env", "debugprint3"),
    ("env", "debugprint4"),
];

fn define_links(linker: &mut Linker<Host>, module: &Module) -> Result<(), wasmi::Error> {
    linker.func_wrap(
        "env",
        "script_get_horizontal_direction",
        api_script_get_horizontal_direction,
    )?;
    linker.func_wrap("env", "blob_free", api_blob_free)?;
    linker.func_wrap(
        "env",
        "buffer_contents_realloc",
        api_buffer_contents_realloc,
    )?;
    linker.func_wrap("env", "buffer_contents_free", api_buffer_contents_free)?;
    linker.func_wrap("env", "buffer_copy_contents", api_buffer_copy_contents)?;
    linker.func_wrap("env", "buffer_set_contents", api_buffer_set_contents)?;
    linker.func_wrap("env", "buffer_get_direction", api_buffer_get_direction)?;
    linker.func_wrap("env", "buffer_get_script", api_buffer_get_script)?;
    linker.func_wrap("env", "buffer_reverse", api_buffer_reverse)?;
    linker.func_wrap(
        "env",
        "buffer_reverse_clusters",
        api_buffer_reverse_clusters,
    )?;
    linker.func_wrap("env", "face_create", api_face_create)?;
    linker.func_wrap("env", "face_copy_table", api_face_copy_table)?;
    linker.func_wrap("env", "face_get_upem", api_face_get_upem)?;
    linker.func_wrap("env", "face_destroy", api_face_destroy)?;
    linker.func_wrap("env", "font_create", api_font_create)?;
    linker.func_wrap("env", "font_destroy", api_font_destroy)?;
    linker.func_wrap("env", "font_get_face", api_font_get_face)?;
    linker.func_wrap("env", "font_get_scale", api_font_get_scale)?;
    linker.func_wrap("env", "font_get_glyph", api_font_get_glyph)?;
    linker.func_wrap(
        "env",
        "font_get_glyph_h_advance",
        api_font_get_glyph_h_advance,
    )?;
    linker.func_wrap(
        "env",
        "font_get_glyph_v_advance",
        api_font_get_glyph_v_advance,
    )?;
    linker.func_wrap("env", "font_get_glyph_extents", api_font_get_glyph_extents)?;
    linker.func_wrap("env", "font_glyph_to_string", api_font_glyph_to_string)?;
    linker.func_wrap(
        "env",
        "font_copy_glyph_outline",
        api_font_copy_glyph_outline,
    )?;
    linker.func_wrap("env", "coords_free", api_coords_free)?;
    linker.func_wrap("env", "font_copy_coords", api_font_copy_coords)?;
    linker.func_wrap("env", "font_set_coords", api_font_set_coords)?;
    linker.func_wrap("env", "glyph_outline_free", api_glyph_outline_free)?;
    linker.func_wrap("env", "shape_with", api_shape_with)?;
    linker.func_wrap("env", "feature_copy_contents", api_feature_copy_contents)?;
    linker.func_wrap("env", "features_free", api_features_free)?;
    linker.func_wrap("env", "debugprint", api_debugprint)?;
    linker.func_wrap("env", "debugprint1", api_debugprint1)?;
    linker.func_wrap("env", "debugprint2", api_debugprint2)?;
    linker.func_wrap("env", "debugprint3", api_debugprint3)?;
    linker.func_wrap("env", "debugprint4", api_debugprint4)?;

    // wasm-bindgen and friends may import helpers we do not implement. Define
    // zero-returning stubs so a module that never calls them still loads.
    for import in module.imports() {
        let module_name = import.module();
        let name = import.name();
        if KNOWN_IMPORTS
            .iter()
            .any(|(known_module, known_name)| *known_module == module_name && *known_name == name)
        {
            continue;
        }
        let ExternType::Func(func_type) = import.ty().clone() else {
            continue;
        };
        linker.func_new(
            module_name,
            name,
            func_type,
            move |_caller, _params, _outputs| Err(wasmi::Error::new("unimplemented import")),
        )?;
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Guest memory helpers
// ---------------------------------------------------------------------------

fn read_u32<T>(ctx: impl wasmi::AsContext<Data = T>, memory: Memory, ptr: u32) -> Option<u32> {
    let mut bytes = [0u8; 4];
    memory
        .read(ctx, usize::try_from(ptr).ok()?, &mut bytes)
        .ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn read_i32<T>(ctx: impl wasmi::AsContext<Data = T>, memory: Memory, ptr: u32) -> Option<i32> {
    Some(read_u32(ctx, memory, ptr)? as i32)
}

fn write_u32<T>(
    ctx: impl wasmi::AsContextMut<Data = T>,
    memory: Memory,
    ptr: u32,
    value: u32,
) -> Option<()> {
    memory
        .write(ctx, usize::try_from(ptr).ok()?, &value.to_le_bytes())
        .ok()
}

fn write_i32<T>(
    ctx: impl wasmi::AsContextMut<Data = T>,
    memory: Memory,
    ptr: u32,
    value: i32,
) -> Option<()> {
    write_u32(ctx, memory, ptr, value as u32)
}

fn write_f32<T>(
    ctx: impl wasmi::AsContextMut<Data = T>,
    memory: Memory,
    ptr: u32,
    value: f32,
) -> Option<()> {
    write_u32(ctx, memory, ptr, value.to_bits())
}

fn read_bytes<T>(
    ctx: impl wasmi::AsContext<Data = T>,
    memory: Memory,
    ptr: u32,
    len: u32,
) -> Option<Vec<u8>> {
    let start = usize::try_from(ptr).ok()?;
    let len = usize::try_from(len).ok()?;
    if start.checked_add(len)? > memory.data_size(&ctx) {
        return None;
    }
    let mut bytes = alloc::vec![0u8; len];
    memory.read(ctx, start, &mut bytes).ok()?;
    Some(bytes)
}

fn write_bytes<T>(
    ctx: impl wasmi::AsContextMut<Data = T>,
    memory: Memory,
    ptr: u32,
    bytes: &[u8],
) -> Option<()> {
    memory.write(ctx, usize::try_from(ptr).ok()?, bytes).ok()
}

fn read_cstr<T>(ctx: impl wasmi::AsContext<Data = T>, memory: Memory, ptr: u32) -> Option<Vec<u8>> {
    let size = memory.data_size(&ctx);
    let start = usize::try_from(ptr).ok()?;
    if start >= size {
        return None;
    }
    let mut output = Vec::new();
    let mut pos = start;
    let mut chunk = [0u8; 256];
    while pos < size && output.len() < 4096 {
        let len = (size - pos).min(chunk.len());
        memory.read(&ctx, pos, &mut chunk[..len]).ok()?;
        if let Some(end) = chunk[..len].iter().position(|&byte| byte == 0) {
            output.extend_from_slice(&chunk[..end]);
            return Some(output);
        }
        output.extend_from_slice(&chunk[..len]);
        pos += len;
    }
    Some(output)
}

/// Safely add an offset to a pointer, returning None on overflow.
fn ptr_add(ptr: u32, offset: u32) -> Option<u32> {
    ptr.checked_add(offset)
}

/// The size of the font's data.
fn font_data_len(font: &ModelFont) -> u64 {
    match font.source() {
        Source::Blob(blob) => blob.as_ref().len() as u64,
        Source::TableFunction(_) => 0,
    }
}

/// Takes `cost` fuel from the module. Returns false if it has less: the
/// module is then left with none, and stops at its next block.
fn spend<T>(caller: &mut Caller<'_, T>, cost: u64) -> bool {
    match caller.get_fuel() {
        Ok(fuel) if fuel >= cost => caller.set_fuel(fuel - cost).is_ok(),
        _ => {
            let _ = caller.set_fuel(0);
            false
        }
    }
}

/// Charges the module for a call into the host: [`CALL_COST`], and `cost` for
/// work that grows with a size.
///
/// The fuel wasmi counts is for the module's own instructions. Without this a
/// module could keep the host busy, copying a table again and again, for as
/// long as it liked on very little fuel. The amounts need not be exact, only
/// not so low that host work is the cheap way to spend time.
fn charge<T>(caller: &mut Caller<'_, T>, cost: u64) -> bool {
    spend(caller, CALL_COST.saturating_add(cost))
}

/// What copying this many bytes costs.
fn bytes_cost(bytes: u64) -> u64 {
    bytes / 8
}

fn bytes_for(count: u32, item_size: u32) -> Option<u32> {
    count.checked_mul(item_size)
}

fn feature_array_size(count: usize) -> Option<(u32, u32)> {
    let count = u32::try_from(count).ok()?;
    Some((count, bytes_for(count, FEATURE_SIZE)?))
}

// ---------------------------------------------------------------------------
// Buffer exchange
// ---------------------------------------------------------------------------

fn api_buffer_copy_contents(
    mut caller: Caller<'_, Host>,
    buffer_token: i32,
    contents_ptr: i32,
) -> i32 {
    let Some(memory) = caller.data().memory else {
        return 0;
    };
    if buffer_token as u32 != BUFFER_TOKEN {
        return 0;
    }
    let contents_ptr = contents_ptr as u32;
    let Some(capacity) = read_u32(&caller, memory, contents_ptr) else {
        return 0;
    };

    // The buffer as the guest's arrays hold it. HarfBuzz copies the buffer's
    // own arrays with one `hb_memcpy` each, and so does this: the items are
    // packed in the host and travel in one write each.
    let (length, info_bytes, pos_bytes) = {
        let state = caller.data_mut();
        let Some(buffer) = state.buffer.as_mut() else {
            return 0;
        };
        if buffer.have_output {
            buffer.sync();
        }
        if !buffer.have_positions {
            buffer.clear_positions();
        }
        let (Some(info_bytes), Some(pos_bytes)) = (pack_infos(buffer), pack_positions(buffer))
        else {
            return 0;
        };
        (
            u32::try_from(buffer.len).unwrap_or(u32::MAX),
            info_bytes,
            pos_bytes,
        )
    };
    if !charge(
        &mut caller,
        bytes_cost(u64::from(length) * u64::from(GLYPH_INFO_SIZE + GLYPH_POSITION_SIZE)),
    ) {
        return 0;
    }

    let (info_ptr, pos_ptr) = if length <= capacity {
        let Some(info_ptr) = read_u32(&caller, memory, contents_ptr + 4) else {
            return 0;
        };
        let Some(pos_ptr) = read_u32(&caller, memory, contents_ptr + 8) else {
            return 0;
        };
        if length > 0 && (info_ptr == 0 || pos_ptr == 0) {
            return 0;
        }
        (info_ptr, pos_ptr)
    } else {
        let Some(info_bytes) = bytes_for(length, GLYPH_INFO_SIZE) else {
            return 0;
        };
        let Some(old_info) = read_u32(&caller, memory, contents_ptr + 4) else {
            return 0;
        };
        let Some(old_pos) = read_u32(&caller, memory, contents_ptr + 8) else {
            return 0;
        };
        let Some(new_info) = host_alloc(&mut caller, info_bytes, 4) else {
            return 0;
        };
        let Some(new_pos) = host_alloc(&mut caller, info_bytes, 4) else {
            caller.data_mut().heap.free(new_info);
            return 0;
        };
        let _ = write_u32(&mut caller, memory, contents_ptr + 4, new_info);
        let _ = write_u32(&mut caller, memory, contents_ptr + 8, new_pos);
        // The arrays that were there are the host's to take back, if the host
        // made them.
        caller.data_mut().heap.free(old_info);
        caller.data_mut().heap.free(old_pos);
        (new_info, new_pos)
    };
    // The length the module gave was only a bound; report what went in.
    let _ = write_u32(&mut caller, memory, contents_ptr, length);

    if length > 0 {
        if write_bytes(&mut caller, memory, info_ptr, &info_bytes).is_none()
            || write_bytes(&mut caller, memory, pos_ptr, &pos_bytes).is_none()
        {
            return 0;
        }
    }
    1
}

/// The buffer's items, as the guest's array of 20-byte items holds them: five
/// 32-bit fields each, little-endian.
fn pack_infos(buffer: &Buffer) -> Option<Vec<u8>> {
    let infos = buffer.info.get(..buffer.len)?;
    let mut bytes = Vec::with_capacity(infos.len() * GLYPH_INFO_SIZE as usize);
    for info in infos {
        for field in [
            info.glyph_id,
            info.mask,
            info.cluster,
            info.vars[0],
            info.vars[1],
        ] {
            bytes.extend_from_slice(&field.to_le_bytes());
        }
    }
    Some(bytes)
}

/// The buffer's positions, in the same shape.
fn pack_positions(buffer: &Buffer) -> Option<Vec<u8>> {
    let positions = buffer.pos.get(..buffer.len)?;
    let mut bytes = Vec::with_capacity(positions.len() * GLYPH_POSITION_SIZE as usize);
    for position in positions {
        for field in [
            position.x_advance as u32,
            position.y_advance as u32,
            position.x_offset as u32,
            position.y_offset as u32,
            position.var,
        ] {
            bytes.extend_from_slice(&field.to_le_bytes());
        }
    }
    Some(bytes)
}

fn api_buffer_set_contents(
    mut caller: Caller<'_, Host>,
    buffer_token: i32,
    contents_ptr: i32,
) -> i32 {
    let Some(memory) = caller.data().memory else {
        return 0;
    };
    if buffer_token as u32 != BUFFER_TOKEN {
        return 0;
    }
    let contents_ptr = contents_ptr as u32;
    let Some(length) = read_u32(&caller, memory, contents_ptr) else {
        return 0;
    };
    let Some(info_ptr) = read_u32(&caller, memory, contents_ptr + 4) else {
        return 0;
    };
    let Some(pos_ptr) = read_u32(&caller, memory, contents_ptr + 8) else {
        return 0;
    };
    if length > 0 && (info_ptr == 0 || pos_ptr == 0) {
        return 0;
    }
    if !charge(
        &mut caller,
        bytes_cost(u64::from(length) * u64::from(GLYPH_INFO_SIZE + GLYPH_POSITION_SIZE)),
    ) {
        return 0;
    }
    let Some(infos) = read_infos(&caller, memory, info_ptr, length) else {
        return 0;
    };
    let Some(positions) = read_positions(&caller, memory, pos_ptr, length) else {
        return 0;
    };

    let state = caller.data_mut();
    let Some(buffer) = state.buffer.as_mut() else {
        return 0;
    };
    if !buffer.set_length(usize::try_from(length).unwrap_or(usize::MAX)) {
        return 0;
    }
    if !buffer.have_positions {
        buffer.clear_positions();
    }
    let (Some(info_slot), Some(pos_slot)) = (
        buffer.info.get_mut(..infos.len()),
        buffer.pos.get_mut(..positions.len()),
    ) else {
        return 0;
    };
    info_slot.copy_from_slice(&infos);
    pos_slot.copy_from_slice(&positions);
    1
}

/// The 32-bit field at `offset` of an item in a guest array.
fn item_u32(item: &[u8], offset: usize) -> Option<u32> {
    let bytes: [u8; 4] = item.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn read_infos<T>(
    ctx: impl wasmi::AsContext<Data = T>,
    memory: Memory,
    ptr: u32,
    length: u32,
) -> Option<Vec<GlyphInfo>> {
    let bytes = bytes_for(length, GLYPH_INFO_SIZE)?;
    // One read of the guest's array, as many items as the module gave.
    let data = read_bytes(&ctx, memory, ptr, bytes)?;
    let mut result = Vec::with_capacity(usize::try_from(length).ok()?);
    for item in data.chunks_exact(GLYPH_INFO_SIZE as usize) {
        result.push(GlyphInfo {
            glyph_id: item_u32(item, 0)?,
            mask: item_u32(item, 4)?,
            cluster: item_u32(item, 8)?,
            vars: [item_u32(item, 12)?, item_u32(item, 16)?],
        });
    }
    Some(result)
}

fn read_positions<T>(
    ctx: impl wasmi::AsContext<Data = T>,
    memory: Memory,
    ptr: u32,
    length: u32,
) -> Option<Vec<GlyphPosition>> {
    let bytes = bytes_for(length, GLYPH_POSITION_SIZE)?;
    let data = read_bytes(&ctx, memory, ptr, bytes)?;
    let mut result = Vec::with_capacity(usize::try_from(length).ok()?);
    for item in data.chunks_exact(GLYPH_POSITION_SIZE as usize) {
        result.push(GlyphPosition {
            x_advance: item_u32(item, 0)? as i32,
            y_advance: item_u32(item, 4)? as i32,
            x_offset: item_u32(item, 8)? as i32,
            y_offset: item_u32(item, 12)? as i32,
            var: item_u32(item, 16)?,
        });
    }
    Some(result)
}

fn api_buffer_contents_realloc(mut caller: Caller<'_, Host>, contents_ptr: i32, size: i32) -> i32 {
    let Some(memory) = caller.data().memory else {
        return 0;
    };
    let contents_ptr = contents_ptr as u32;
    let size = size as u32;
    let Some(length) = read_u32(&caller, memory, contents_ptr) else {
        return 0;
    };
    if size <= length {
        return 1;
    }
    let Some(old_info) = read_u32(&caller, memory, contents_ptr + 4) else {
        return 0;
    };
    let Some(old_pos) = read_u32(&caller, memory, contents_ptr + 8) else {
        return 0;
    };
    let Some(bytes) = bytes_for(size, GLYPH_INFO_SIZE) else {
        return 0;
    };
    if !charge(&mut caller, bytes_cost(u64::from(bytes) * 2)) {
        return 0;
    }
    let Some(new_info) = host_alloc(&mut caller, bytes, 4) else {
        return 0;
    };
    let Some(new_pos) = host_alloc(&mut caller, bytes, 4) else {
        caller.data_mut().heap.free(new_info);
        return 0;
    };
    if length > 0 {
        let Some(old_bytes) = bytes_for(length, GLYPH_INFO_SIZE) else {
            return 0;
        };
        let Some(infos) = read_bytes(&caller, memory, old_info, old_bytes) else {
            return 0;
        };
        if write_bytes(&mut caller, memory, new_info, &infos).is_none() {
            return 0;
        }
        let Some(positions) = read_bytes(&caller, memory, old_pos, old_bytes) else {
            return 0;
        };
        if write_bytes(&mut caller, memory, new_pos, &positions).is_none() {
            return 0;
        }
    }
    let _ = write_u32(&mut caller, memory, contents_ptr, size);
    let _ = write_u32(&mut caller, memory, contents_ptr + 4, new_info);
    let _ = write_u32(&mut caller, memory, contents_ptr + 8, new_pos);
    // The arrays that were there are the host's to take back, if the host
    // made them.
    caller.data_mut().heap.free(old_info);
    caller.data_mut().heap.free(old_pos);
    1
}

fn api_buffer_contents_free(mut caller: Caller<'_, Host>, contents_ptr: i32) {
    let Some(memory) = caller.data().memory else {
        return;
    };
    if !charge(&mut caller, 0) {
        return;
    }
    let contents_ptr = contents_ptr as u32;
    for offset in [4, 8] {
        free_field(&mut caller, memory, contents_ptr, offset);
    }
    for offset in [0, 4, 8] {
        if let Some(addr) = ptr_add(contents_ptr, offset) {
            let _ = write_u32(&mut caller, memory, addr, 0);
        }
    }
}

fn api_buffer_get_direction(mut caller: Caller<'_, Host>, buffer_token: i32) -> i32 {
    if buffer_token as u32 != BUFFER_TOKEN || !charge(&mut caller, 0) {
        return DIRECTION_INVALID as i32;
    }
    let Some(direction) = caller.data().buffer.as_ref().map(|buffer| buffer.direction) else {
        return DIRECTION_INVALID as i32;
    };
    direction_to_wasm(direction) as i32
}

fn api_buffer_get_script(mut caller: Caller<'_, Host>, buffer_token: i32) -> i32 {
    if buffer_token as u32 != BUFFER_TOKEN || !charge(&mut caller, 0) {
        return 0;
    }
    let Some(script) = caller
        .data()
        .buffer
        .as_ref()
        .and_then(|buffer| buffer.script)
    else {
        return 0;
    };
    u32::from_be_bytes(script.tag().to_be_bytes()) as i32
}

fn api_buffer_reverse(mut caller: Caller<'_, Host>, buffer_token: i32) {
    if buffer_token as u32 != BUFFER_TOKEN {
        return;
    }
    let Some(items) = caller
        .data()
        .buffer
        .as_ref()
        .map(|buffer| buffer.len as u64)
    else {
        return;
    };
    if !charge(&mut caller, items) {
        return;
    }
    if let Some(buffer) = caller.data_mut().buffer.as_mut() {
        buffer.reverse();
    }
}

fn api_buffer_reverse_clusters(mut caller: Caller<'_, Host>, buffer_token: i32) {
    if buffer_token as u32 != BUFFER_TOKEN {
        return;
    }
    let Some(items) = caller
        .data()
        .buffer
        .as_ref()
        .map(|buffer| buffer.len as u64)
    else {
        return;
    };
    if !charge(&mut caller, items) {
        return;
    }
    if let Some(buffer) = caller.data_mut().buffer.as_mut() {
        buffer.reverse_clusters();
    }
}

fn direction_to_wasm(direction: Direction) -> u32 {
    match direction {
        Direction::Invalid => DIRECTION_INVALID,
        Direction::LeftToRight => DIRECTION_LTR,
        Direction::RightToLeft => DIRECTION_RTL,
        Direction::TopToBottom => DIRECTION_TTB,
        Direction::BottomToTop => DIRECTION_BTT,
    }
}

// ---------------------------------------------------------------------------
// Fonts and faces
// ---------------------------------------------------------------------------

/// The font holding a face's data: the root's, or one the guest created.
fn face_font(state: &Host, token: u32) -> Option<&ModelFont> {
    if token == ROOT_FACE_TOKEN {
        Some(state.root.as_ref()?.font())
    } else {
        state.faces.get(&token).map(|face| &face.font)
    }
}

/// Runs `f` with a view of a face's raw tables.
///
/// The model font's own table access applies variations and does not hand out
/// raw bytes, so reading a table for the guest starts from the blob again.
fn with_face_ref<T>(state: &Host, token: u32, f: impl FnOnce(FontRef<'_>) -> T) -> Option<T> {
    let font = face_font(state, token)?;
    let (Source::Blob(blob), Kind::Sfnt(_, index)) = (font.source(), font.kind()) else {
        return None;
    };
    let font_ref = FontRef::from_index(blob, index).ok()?;
    Some(f(font_ref))
}

fn api_face_create(mut caller: Caller<'_, Host>, blob_ptr: i32, index: i32) -> i32 {
    let Some(memory) = caller.data().memory else {
        return 0;
    };
    let blob_ptr = blob_ptr as u32;
    let Some(length) = read_u32(&caller, memory, blob_ptr) else {
        return 0;
    };
    let Some(data_ptr) = read_u32(&caller, memory, blob_ptr + 4) else {
        return 0;
    };
    // The host keeps a copy of the data, outside the module's memory.
    if !caller.data().can_create(u64::from(length))
        || !charge(&mut caller, 4096 + bytes_cost(u64::from(length)))
    {
        return 0;
    }
    let Some(data) = read_bytes(&caller, memory, data_ptr, length) else {
        return 0;
    };
    let index = index as u32;
    // Parsing the face here means the fonts the guest makes from it share
    // the data and the table directory.
    let Some(font) = ModelFont::new(data, index) else {
        return 0;
    };
    let state = caller.data_mut();
    state.object_bytes += u64::from(length);
    let token = state.new_token();
    state.faces.insert(
        token,
        WasmFace {
            font,
            bytes: u64::from(length),
        },
    );
    i32::try_from(token).unwrap_or(0)
}

fn api_face_destroy(mut caller: Caller<'_, Host>, face_token: i32) {
    // The root face has no token of its own, so it cannot be destroyed from
    // here.
    let state = caller.data_mut();
    if let Some(face) = state.faces.remove(&(face_token as u32)) {
        // The host no longer holds the data, so the allowance it was taking
        // goes back.
        state.object_bytes = state.object_bytes.saturating_sub(face.bytes);
    }
}

fn api_face_copy_table(
    mut caller: Caller<'_, Host>,
    face_token: i32,
    table_tag: i32,
    blob_ptr: i32,
) -> i32 {
    let Some(memory) = caller.data().memory else {
        return 0;
    };
    let tag = RawTag::from_be_bytes((table_tag as u32).to_be_bytes());
    let blob_ptr = blob_ptr as u32;
    let Some(capacity) = read_u32(&caller, memory, blob_ptr) else {
        return 0;
    };
    let Some(data_ptr) = read_u32(&caller, memory, blob_ptr + 4) else {
        return 0;
    };
    let state = caller.data();
    // A table the face does not have is empty rather than missing, as
    // `hb_face_reference_table` gives it: zero bytes fit in any array, so a
    // module probing for an optional table sees a length of 0.
    let table_len = with_face_ref(state, face_token as u32, |font_ref| {
        font_ref.table_data(tag).map_or(0, |data| data.len())
    });
    let Some(table_len) = table_len else {
        return 0;
    };
    if !charge(&mut caller, bytes_cost(table_len as u64)) {
        return 0;
    }
    let state = caller.data();
    let table = with_face_ref(state, face_token as u32, |font_ref| {
        font_ref
            .table_data(tag)
            .map_or_else(Vec::new, |data| data.as_bytes().to_vec())
    });
    let Some(table) = table else {
        return 0;
    };
    let length = u32::try_from(table.len()).unwrap_or(u32::MAX);
    if length <= capacity && (length == 0 || data_ptr != 0) {
        if length > 0 && write_bytes(&mut caller, memory, data_ptr, &table).is_none() {
            return 0;
        }
        // The length the module gave was only a bound; report what went in.
        let _ = write_u32(&mut caller, memory, blob_ptr, length);
        return 1;
    }
    let Some(new_ptr) = host_alloc(&mut caller, length, 4) else {
        return 0;
    };
    if write_bytes(&mut caller, memory, new_ptr, &table).is_none() {
        caller.data_mut().heap.free(new_ptr);
        return 0;
    }
    let _ = write_u32(&mut caller, memory, blob_ptr, length);
    let _ = write_u32(&mut caller, memory, blob_ptr + 4, new_ptr);
    // The blob's old data is the host's to take back, if the host made it.
    caller.data_mut().heap.free(data_ptr);
    1
}

fn api_face_get_upem(mut caller: Caller<'_, Host>, face_token: i32) -> i32 {
    if !charge(&mut caller, 0) {
        return 0;
    }
    let state = caller.data();
    let upem = face_font(state, face_token as u32)
        .and_then(|face| face.tables().head().ok())
        .map(|head| u32::from(head.units_per_em()));
    upem.and_then(|value| i32::try_from(value).ok())
        .unwrap_or(0)
}

fn root_scale(root: &Root) -> (i32, i32) {
    let upem = f32::from(root.font().units_per_em());
    let scale = root.scale();
    (
        scale.scale_x_unrounded(upem).round() as i32,
        scale.scale_y_unrounded(upem).round() as i32,
    )
}

/// The root font as a font of its own: the same data at the same location,
/// with caches of its own.
///
/// The instance the host belongs to is kept in the root font's shaping cache,
/// so a font that shared the root's data here would keep the cache alive, and
/// the cache the font, for as long as either lives. A font over the same blob
/// has no share in the root's caches, and nothing to keep alive.
fn detached_root(state: &Host) -> Option<ModelFont> {
    let root = state.root.as_ref()?.font();
    let (Source::Blob(_), Kind::Sfnt(_, index)) = (root.source(), root.kind()) else {
        return None;
    };
    let font = ModelFont::new(root.source().clone(), index)?;
    // A varied font is at the location its instance named.
    let coords = root.normalized_coords();
    if coords.is_empty() {
        return Some(font);
    }
    Some(
        font.instance_builder()
            .normalized_coords(coords.to_vec())
            .build(),
    )
}

fn api_font_create(mut caller: Caller<'_, Host>, face_token: i32) -> i32 {
    if !caller.data().can_create_object() || !charge(&mut caller, 4096) {
        return 0;
    }
    let state = caller.data();
    let Some(face) = face_font(state, face_token as u32) else {
        return 0;
    };
    let font = if face_token as u32 == ROOT_FACE_TOKEN {
        let Some(font) = detached_root(state) else {
            return 0;
        };
        font
    } else {
        // A font at the face's default location, sharing the face's data and
        // parsed tables rather than copying the font file.
        face.instance_builder().build()
    };
    let upem = i32::from(font.units_per_em());
    let state = caller.data_mut();
    let token = state.new_token();
    state.fonts.insert(
        token,
        WasmFontEntry {
            face: face_token as u32,
            font,
            x_scale: upem,
            y_scale: upem,
        },
    );
    i32::try_from(token).unwrap_or(0)
}

fn api_font_destroy(mut caller: Caller<'_, Host>, font_token: i32) {
    // The root font has no token of its own, so it cannot be destroyed from
    // here.
    caller.data_mut().fonts.remove(&(font_token as u32));
}

fn api_font_get_face(mut caller: Caller<'_, Host>, font_token: i32) -> i32 {
    if !charge(&mut caller, 0) {
        return 0;
    }
    let token = font_token as u32;
    if token == ROOT_FONT_TOKEN {
        return ROOT_FACE_TOKEN as i32;
    }
    let state = caller.data_mut();
    let Some(entry) = state.fonts.get(&token) else {
        return 0;
    };
    let face = entry.face;
    if face == ROOT_FACE_TOKEN || state.faces.contains_key(&face) {
        return i32::try_from(face).unwrap_or(0);
    }
    // The guest destroyed the face and kept the font. The font holds the
    // data, so give the face a new token for it, as HarfBuzz does.
    let (Source::Blob(_), Kind::Sfnt(_, index)) = (entry.font.source(), entry.font.kind()) else {
        return 0;
    };
    let Some(font) = ModelFont::new(entry.font.source().clone(), index) else {
        return 0;
    };
    let bytes = font_data_len(&font);
    if !state.can_create(bytes) {
        return 0;
    }
    let new_face = state.new_token();
    state.object_bytes += bytes;
    state.faces.insert(new_face, WasmFace { font, bytes });
    if let Some(entry) = state.fonts.get_mut(&token) {
        entry.face = new_face;
    }
    i32::try_from(new_face).unwrap_or(0)
}

fn font_scale(state: &Host, font_token: u32) -> Option<(i32, i32)> {
    if font_token == ROOT_FONT_TOKEN {
        Some(root_scale(state.root.as_ref()?))
    } else {
        state
            .fonts
            .get(&font_token)
            .map(|entry| (entry.x_scale, entry.y_scale))
    }
}

fn api_font_get_scale(mut caller: Caller<'_, Host>, font_token: i32, x_ptr: i32, y_ptr: i32) {
    let Some(memory) = caller.data().memory else {
        return;
    };
    if !charge(&mut caller, 0) {
        return;
    }
    let Some((x_scale, y_scale)) = font_scale(caller.data(), font_token as u32) else {
        return;
    };
    let _ = write_i32(&mut caller, memory, x_ptr as u32, x_scale);
    let _ = write_i32(&mut caller, memory, y_ptr as u32, y_scale);
}

fn with_shaper_font<T>(
    state: &Host,
    font_token: u32,
    f: impl FnOnce(&ShaperFont<'_, '_>) -> T,
) -> Option<T> {
    if font_token == ROOT_FONT_TOKEN {
        Some(state.root.as_ref()?.with_shaper(f))
    } else {
        let entry = state.fonts.get(&font_token)?;
        Some(f(&ShaperFont::new(&entry.font)))
    }
}

fn api_font_get_glyph(
    mut caller: Caller<'_, Host>,
    font_token: i32,
    codepoint: i32,
    variation_selector: i32,
) -> i32 {
    if !charge(&mut caller, 0) {
        return 0;
    }
    let state = caller.data();
    let glyph = with_shaper_font(state, font_token as u32, |font| {
        let codepoint = codepoint as u32;
        let selector = variation_selector as u32;
        if selector != 0 {
            font.variation_glyph(codepoint, selector)
        } else {
            font.nominal_glyph(codepoint)
        }
    });
    glyph
        .flatten()
        .and_then(|glyph| i32::try_from(glyph.to_u32()).ok())
        .unwrap_or(0)
}

fn api_font_get_glyph_h_advance(mut caller: Caller<'_, Host>, font_token: i32, glyph: i32) -> i32 {
    // May take the variations of the whole glyph.
    if !charge(&mut caller, 1024) {
        return 0;
    }
    with_shaper_font(caller.data(), font_token as u32, |font| {
        font.glyph_h_advance(GlyphId::new(glyph as u32))
    })
    .unwrap_or(0)
}

fn api_font_get_glyph_v_advance(mut caller: Caller<'_, Host>, font_token: i32, glyph: i32) -> i32 {
    if !charge(&mut caller, 1024) {
        return 0;
    }
    with_shaper_font(caller.data(), font_token as u32, |font| {
        font.glyph_v_advance(GlyphId::new(glyph as u32))
    })
    .unwrap_or(0)
}

fn api_font_get_glyph_extents(
    mut caller: Caller<'_, Host>,
    font_token: i32,
    glyph: i32,
    extents_ptr: i32,
) -> i32 {
    let Some(memory) = caller.data().memory else {
        return 0;
    };
    // May draw the glyph.
    if !charge(&mut caller, 4096) {
        return 0;
    }
    let extents = with_shaper_font(caller.data(), font_token as u32, |font| {
        font.glyph_extents(GlyphId::new(glyph as u32))
    });
    let Some(Some(extents)) = extents else {
        return 0;
    };
    let base = extents_ptr as u32;
    let ok = write_i32(&mut caller, memory, base, extents.x_bearing).is_some()
        && write_i32(&mut caller, memory, base + 4, extents.y_bearing).is_some()
        && write_i32(&mut caller, memory, base + 8, extents.width).is_some()
        && write_i32(&mut caller, memory, base + 12, extents.height).is_some();
    i32::from(ok)
}

fn api_font_glyph_to_string(
    mut caller: Caller<'_, Host>,
    font_token: i32,
    glyph: i32,
    string_ptr: i32,
    size: i32,
) {
    let Some(memory) = caller.data().memory else {
        return;
    };
    if size <= 0 || !charge(&mut caller, 256) {
        return;
    }
    let name = with_shaper_font(caller.data(), font_token as u32, |font| {
        font.glyph_name(GlyphId::new(glyph as u32))
    });
    let Some(name) = name else {
        return;
    };
    // A glyph with no name is `gidN`, as `hb_font_glyph_to_string` writes it.
    // The host always leaves a string, so a module that reads the array back
    // gets one that ends.
    let fallback;
    let bytes = if let Some(name) = &name {
        name.as_str().as_bytes()
    } else {
        fallback = alloc::format!("gid{}", glyph as u32);
        fallback.as_bytes()
    };
    let max = usize::try_from(size as u32 - 1).unwrap_or(0);
    let count = bytes.len().min(max);
    let string_ptr = string_ptr as u32;
    if write_bytes(&mut caller, memory, string_ptr, &bytes[..count]).is_none() {
        return;
    }
    if let Some(addr) = ptr_add(string_ptr, count as u32) {
        let _ = write_bytes(&mut caller, memory, addr, &[0]);
    }
}

fn api_coords_free(mut caller: Caller<'_, Host>, coords_ptr: i32) {
    let Some(memory) = caller.data().memory else {
        return;
    };
    let coords_ptr = coords_ptr as u32;
    free_field(&mut caller, memory, coords_ptr, 4);
    for offset in [0, 4] {
        if let Some(addr) = ptr_add(coords_ptr, offset) {
            let _ = write_u32(&mut caller, memory, addr, 0);
        }
    }
}

fn api_font_copy_coords(mut caller: Caller<'_, Host>, font_token: i32, coords_ptr: i32) -> i32 {
    let Some(memory) = caller.data().memory else {
        return 0;
    };
    let coords_ptr = coords_ptr as u32;
    let Some(capacity) = read_u32(&caller, memory, coords_ptr) else {
        return 0;
    };
    let Some(data_ptr) = read_u32(&caller, memory, coords_ptr + 4) else {
        return 0;
    };
    let coords: Vec<i32> = with_shaper_font(caller.data(), font_token as u32, |font| {
        font.normalized_coords()
            .iter()
            .map(|coord| i32::from(coord.to_bits()))
            .collect()
    })
    .unwrap_or_default();
    let length = u32::try_from(coords.len()).unwrap_or(u32::MAX);
    if !charge(&mut caller, u64::from(length)) {
        return 0;
    }
    if length <= capacity {
        if length > 0 && data_ptr == 0 {
            return 0;
        }
        for (index, coord) in coords.iter().enumerate() {
            if write_i32(&mut caller, memory, data_ptr + index as u32 * 4, *coord).is_none() {
                return 0;
            }
        }
        // The length the module gave was only a bound; report what went in.
        let _ = write_u32(&mut caller, memory, coords_ptr, length);
        return 1;
    }
    let Some(new_ptr) = host_alloc(&mut caller, length * 4, 4) else {
        return 0;
    };
    for (index, coord) in coords.iter().enumerate() {
        if write_i32(&mut caller, memory, new_ptr + index as u32 * 4, *coord).is_none() {
            caller.data_mut().heap.free(new_ptr);
            return 0;
        }
    }
    let _ = write_u32(&mut caller, memory, coords_ptr, length);
    let _ = write_u32(&mut caller, memory, coords_ptr + 4, new_ptr);
    // The old coordinates are the host's to take back, if the host made them.
    caller.data_mut().heap.free(data_ptr);
    1
}

fn api_font_set_coords(mut caller: Caller<'_, Host>, font_token: i32, coords_ptr: i32) -> i32 {
    let Some(memory) = caller.data().memory else {
        return 0;
    };
    let token = font_token as u32;
    if token == ROOT_FONT_TOKEN {
        // The root font is borrowed immutably; a guest that needs a varied
        // font should instantiate a new one from a face.
        return 0;
    }
    let coords_ptr = coords_ptr as u32;
    let Some(length) = read_u32(&caller, memory, coords_ptr) else {
        return 0;
    };
    let Some(data_ptr) = read_u32(&caller, memory, coords_ptr + 4) else {
        return 0;
    };
    let Some(end) = usize::try_from(data_ptr)
        .ok()
        .and_then(|start| start.checked_add(usize::try_from(length).ok()?.checked_mul(4)?))
    else {
        return 0;
    };
    if end > memory.data_size(&caller) {
        return 0;
    }
    // Makes a new instance of the font.
    if !charge(&mut caller, 4096 + u64::from(length)) {
        return 0;
    }
    let mut coords = Vec::with_capacity(usize::try_from(length).unwrap_or(0));
    for index in 0..length {
        let Some(value) = read_i32(&caller, memory, data_ptr + index * 4) else {
            return 0;
        };
        coords.push(F2Dot14::from_bits(value as i16));
    }
    let state = caller.data_mut();
    let Some(entry) = state.fonts.get_mut(&token) else {
        return 0;
    };
    entry.font = entry
        .font
        .instance_builder()
        .normalized_coords(coords)
        .build();
    1
}

// ---------------------------------------------------------------------------
// Outlines
// ---------------------------------------------------------------------------

struct RecordingPen<'a> {
    scale: &'a Scale,
    points: Vec<(f32, f32, u32)>,
    contours: Vec<u32>,
}

impl PathSink for RecordingPen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.points.push((
            self.scale.scale_x_unrounded(x),
            self.scale.scale_y_unrounded(y),
            MOVE_TO,
        ));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.points.push((
            self.scale.scale_x_unrounded(x),
            self.scale.scale_y_unrounded(y),
            LINE_TO,
        ));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.points.push((
            self.scale.scale_x_unrounded(cx0),
            self.scale.scale_y_unrounded(cy0),
            QUADRATIC_TO,
        ));
        self.points.push((
            self.scale.scale_x_unrounded(x),
            self.scale.scale_y_unrounded(y),
            QUADRATIC_TO,
        ));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.points.push((
            self.scale.scale_x_unrounded(cx0),
            self.scale.scale_y_unrounded(cy0),
            CUBIC_TO,
        ));
        self.points.push((
            self.scale.scale_x_unrounded(cx1),
            self.scale.scale_y_unrounded(cy1),
            CUBIC_TO,
        ));
        self.points.push((
            self.scale.scale_x_unrounded(x),
            self.scale.scale_y_unrounded(y),
            CUBIC_TO,
        ));
    }

    fn close(&mut self) {
        let end = u32::try_from(self.points.len()).unwrap_or(u32::MAX);
        self.contours.push(end);
    }
}

fn api_font_copy_glyph_outline(
    mut caller: Caller<'_, Host>,
    font_token: i32,
    glyph: i32,
    outline_ptr: i32,
) -> i32 {
    let Some(memory) = caller.data().memory else {
        return 0;
    };
    let outline_ptr = outline_ptr as u32;
    let Some(capacity) = read_u32(&caller, memory, outline_ptr) else {
        return 0;
    };
    let Some(points_ptr) = read_u32(&caller, memory, outline_ptr + 4) else {
        return 0;
    };
    let Some(contour_capacity) = read_u32(&caller, memory, outline_ptr + 8) else {
        return 0;
    };
    let Some(contours_ptr) = read_u32(&caller, memory, outline_ptr + 12) else {
        return 0;
    };
    if !charge(&mut caller, 4096) {
        return 0;
    }

    let recorded = with_shaper_font(caller.data(), font_token as u32, |font| {
        let scale = font.scale();
        let mut pen = RecordingPen {
            scale: &scale,
            points: Vec::new(),
            contours: Vec::new(),
        };
        if let Some(glyph) = font.outline_glyphs().get(GlyphId::new(glyph as u32)) {
            let _ = glyph.draw(&DrawOptions::default(), DrawMemory::Scratch, &mut pen);
        }
        (pen.points, pen.contours)
    });
    let Some((points, contours)) = recorded else {
        return 0;
    };

    let length = u32::try_from(points.len()).unwrap_or(u32::MAX);
    let contour_length = u32::try_from(contours.len()).unwrap_or(u32::MAX);
    // What it took to draw is known only now.
    if !spend(&mut caller, u64::from(length) * 64) {
        return 0;
    }
    let (points_ptr, contours_ptr) =
        if length <= capacity && contour_length <= contour_capacity && points_ptr != 0 {
            (points_ptr, contours_ptr)
        } else {
            let Some(points_bytes) = bytes_for(length, OUTLINE_POINT_SIZE) else {
                return 0;
            };
            let Some(new_points) = host_alloc(&mut caller, points_bytes, 4) else {
                return 0;
            };
            let Some(new_contours) = host_alloc(&mut caller, contour_length * 4, 4) else {
                caller.data_mut().heap.free(new_points);
                return 0;
            };
            let _ = write_u32(&mut caller, memory, outline_ptr + 4, new_points);
            let _ = write_u32(&mut caller, memory, outline_ptr + 12, new_contours);
            // The old arrays are the host's to take back, if the host made
            // them.
            caller.data_mut().heap.free(points_ptr);
            caller.data_mut().heap.free(contours_ptr);
            (new_points, new_contours)
        };
    // The counts the module gave were only bounds; report what went in.
    let _ = write_u32(&mut caller, memory, outline_ptr, length);
    let _ = write_u32(&mut caller, memory, outline_ptr + 8, contour_length);

    for (index, (x, y, kind)) in points.iter().enumerate() {
        let base = points_ptr + index as u32 * OUTLINE_POINT_SIZE;
        if write_f32(&mut caller, memory, base, *x).is_none()
            || write_f32(&mut caller, memory, base + 4, *y).is_none()
            || write_u32(&mut caller, memory, base + 8, *kind).is_none()
        {
            return 0;
        }
    }
    for (index, contour) in contours.iter().enumerate() {
        if write_u32(
            &mut caller,
            memory,
            contours_ptr + index as u32 * 4,
            *contour,
        )
        .is_none()
        {
            return 0;
        }
    }
    1
}

fn api_glyph_outline_free(mut caller: Caller<'_, Host>, outline_ptr: i32) {
    let Some(memory) = caller.data().memory else {
        return;
    };
    if !charge(&mut caller, 0) {
        return;
    }
    let outline_ptr = outline_ptr as u32;
    for offset in [4, 12] {
        free_field(&mut caller, memory, outline_ptr, offset);
    }
    for offset in [0, 4, 8, 12] {
        if let Some(addr) = ptr_add(outline_ptr, offset) {
            let _ = write_u32(&mut caller, memory, addr, 0);
        }
    }
}

fn api_blob_free(mut caller: Caller<'_, Host>, blob_ptr: i32) {
    let Some(memory) = caller.data().memory else {
        return;
    };
    if !charge(&mut caller, 0) {
        return;
    }
    let blob_ptr = blob_ptr as u32;
    free_field(&mut caller, memory, blob_ptr, 4);
    for offset in [0, 4] {
        if let Some(addr) = ptr_add(blob_ptr, offset) {
            let _ = write_u32(&mut caller, memory, addr, 0);
        }
    }
}

// ---------------------------------------------------------------------------
// Features and sub-shaping
// ---------------------------------------------------------------------------

fn read_features<T>(
    ctx: impl wasmi::AsContext<Data = T>,
    memory: Memory,
    ptr: u32,
    count: u32,
) -> Option<Vec<Feature>> {
    if count == 0 {
        return Some(Vec::new());
    }
    if ptr == 0 {
        return None;
    }
    let bytes = bytes_for(count, FEATURE_SIZE)?;
    if usize::try_from(ptr)
        .ok()?
        .checked_add(usize::try_from(bytes).ok()?)?
        > memory.data_size(&ctx)
    {
        return None;
    }
    let mut features = Vec::with_capacity(usize::try_from(count).ok()?);
    for index in 0..count {
        let base = ptr + index.checked_mul(FEATURE_SIZE)?;
        let tag = read_u32(&ctx, memory, base)?;
        features.push(Feature {
            tag: Tag::from_be_bytes(tag.to_be_bytes()),
            value: read_u32(&ctx, memory, base + 4)?,
            start: read_u32(&ctx, memory, base + 8)?,
            end: read_u32(&ctx, memory, base + 12)?,
        });
    }
    Some(features)
}

fn api_feature_copy_contents(
    mut caller: Caller<'_, Host>,
    features_ptr: i32,
    count: i32,
    output_ptr: i32,
) -> i32 {
    let Some(memory) = caller.data().memory else {
        return 0;
    };
    let output_ptr = output_ptr as u32;
    let count = count as u32;
    if count == 0 {
        let _ = write_u32(&mut caller, memory, output_ptr, 0);
        if let Some(addr) = ptr_add(output_ptr, 4) {
            let _ = write_u32(&mut caller, memory, addr, 0);
        }
        return 1;
    }
    let Some(bytes) = bytes_for(count, FEATURE_SIZE) else {
        return 0;
    };
    if !charge(&mut caller, bytes_cost(u64::from(bytes))) {
        return 0;
    }
    let Some(data) = read_bytes(&caller, memory, features_ptr as u32, bytes) else {
        return 0;
    };
    let Some(new_ptr) = host_alloc(&mut caller, bytes, 4) else {
        return 0;
    };
    if write_bytes(&mut caller, memory, new_ptr, &data).is_none() {
        return 0;
    }
    let _ = write_u32(&mut caller, memory, output_ptr, count);
    if let Some(addr) = ptr_add(output_ptr, 4) {
        let _ = write_u32(&mut caller, memory, addr, new_ptr);
    }
    1
}

fn api_features_free(mut caller: Caller<'_, Host>, features_ptr: i32) {
    let Some(memory) = caller.data().memory else {
        return;
    };
    if !charge(&mut caller, 0) {
        return;
    }
    let features_ptr = features_ptr as u32;
    free_field(&mut caller, memory, features_ptr, 4);
    for offset in [0, 4] {
        if let Some(addr) = ptr_add(features_ptr, offset) {
            let _ = write_u32(&mut caller, memory, addr, 0);
        }
    }
}

fn api_shape_with(
    mut caller: Caller<'_, Host>,
    font_token: i32,
    buffer_token: i32,
    features_ptr: i32,
    feature_count: i32,
    shaper_ptr: i32,
) -> i32 {
    let Some(memory) = caller.data().memory else {
        return 0;
    };
    if buffer_token as u32 != BUFFER_TOKEN {
        return 0;
    }
    let Some(shaper) = read_cstr(&caller, memory, shaper_ptr as u32) else {
        return 0;
    };
    // The guest's shaper name becomes a one-element list, as in HarfBuzz.
    // "wasm" would re-enter this host, so it is not a shaper the guest may
    // delegate to.
    let shaper = match shaper.as_slice() {
        b"ot" => Shaper::Ot,
        _ => return 0,
    };
    let Some(features) = read_features(&caller, memory, features_ptr as u32, feature_count as u32)
    else {
        return 0;
    };
    // Shaping takes time by the item.
    let Some(items) = caller
        .data()
        .buffer
        .as_ref()
        .map(|buffer| buffer.len as u64)
    else {
        return 0;
    };
    if !charge(&mut caller, 4096 + items.saturating_mul(4096)) {
        return 0;
    }

    let state = caller.data_mut();
    let options = ShapeOptions::new()
        .features(&features)
        .point_size(state.point_size)
        .shapers(core::slice::from_ref(&shaper));
    let Some(direction) = state.buffer.as_ref().map(|buffer| buffer.direction) else {
        return 0;
    };
    if direction == Direction::Invalid {
        return 0;
    }
    let result = if font_token as u32 == ROOT_FONT_TOKEN {
        let Some(root) = state.root.as_ref() else {
            return 0;
        };
        root.with_shaper(|shaper| {
            state
                .buffer
                .as_mut()
                .map_or(Err(ShapeError::WasmShapingFailed), |buffer| {
                    crate::shape::shape(shaper, buffer, options)
                })
        })
    } else {
        let Some(entry) = state.fonts.get(&(font_token as u32)) else {
            return 0;
        };
        let Some(buffer) = state.buffer.as_mut() else {
            return 0;
        };
        crate::shape::shape(&ShaperFont::new(&entry.font), buffer, options)
    };
    // Shaping under `shape_with` leaves with the default limits, so put the
    // guest call's bounds back before the module runs again.
    if let Some(buffer) = state.buffer.as_mut() {
        buffer.set_limits();
    }
    i32::from(result.is_ok())
}

// ---------------------------------------------------------------------------
// Script direction
// ---------------------------------------------------------------------------

fn api_script_get_horizontal_direction(mut caller: Caller<'_, Host>, script: i32) -> i32 {
    if !charge(&mut caller, 0) {
        return DIRECTION_INVALID as i32;
    }
    let tag = Tag::from_u32(script as u32);
    let Some(script) = Script::from_iso15924_tag(tag) else {
        return DIRECTION_INVALID as i32;
    };
    match Direction::from_script(script) {
        Some(Direction::RightToLeft) => DIRECTION_RTL as i32,
        Some(Direction::LeftToRight) => DIRECTION_LTR as i32,
        _ => DIRECTION_INVALID as i32,
    }
}

// ---------------------------------------------------------------------------
// Debug output
// ---------------------------------------------------------------------------

/// Prints a module's debug message to stderr, in debug builds only.
///
/// A font's module is not trusted, so a release build does not let it write
/// to the embedder's stderr. HarfBuzz likewise compiles these messages out
/// unless it is built with `HB_DEBUG_WASM`.
fn debug_message<T>(caller: &Caller<'_, T>, memory: Memory, ptr: u32, args: &[i32]) {
    #[cfg(all(feature = "std", debug_assertions))]
    {
        use std::io::Write as _;

        let Some(message) = read_cstr(caller, memory, ptr) else {
            return;
        };
        let mut text = String::from_utf8_lossy(&message).into_owned();
        for arg in args {
            let _ = write!(text, ": {arg}");
        }
        // Not `eprintln!`, which panics if stderr cannot be written.
        let _ = writeln!(std::io::stderr(), "[wasm] {text}");
    }
    #[cfg(not(all(feature = "std", debug_assertions)))]
    {
        let _ = (caller, memory, ptr, args);
    }
}

fn api_debugprint(mut caller: Caller<'_, Host>, ptr: i32) {
    let Some(memory) = caller.data().memory else {
        return;
    };
    if !charge(&mut caller, 1024) {
        return;
    }
    debug_message(&caller, memory, ptr as u32, &[]);
}

fn api_debugprint1(mut caller: Caller<'_, Host>, ptr: i32, arg1: i32) {
    let Some(memory) = caller.data().memory else {
        return;
    };
    if !charge(&mut caller, 1024) {
        return;
    }
    debug_message(&caller, memory, ptr as u32, &[arg1]);
}

fn api_debugprint2(mut caller: Caller<'_, Host>, ptr: i32, arg1: i32, arg2: i32) {
    let Some(memory) = caller.data().memory else {
        return;
    };
    if !charge(&mut caller, 1024) {
        return;
    }
    debug_message(&caller, memory, ptr as u32, &[arg1, arg2]);
}

fn api_debugprint3(mut caller: Caller<'_, Host>, ptr: i32, arg1: i32, arg2: i32, arg3: i32) {
    let Some(memory) = caller.data().memory else {
        return;
    };
    if !charge(&mut caller, 1024) {
        return;
    }
    debug_message(&caller, memory, ptr as u32, &[arg1, arg2, arg3]);
}

fn api_debugprint4(
    mut caller: Caller<'_, Host>,
    ptr: i32,
    arg1: i32,
    arg2: i32,
    arg3: i32,
    arg4: i32,
) {
    let Some(memory) = caller.data().memory else {
        return;
    };
    if !charge(&mut caller, 1024) {
        return;
    }
    debug_message(&caller, memory, ptr as u32, &[arg1, arg2, arg3, arg4]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_count_and_bytes_fit_the_guest_abi() {
        let max = u32::MAX / FEATURE_SIZE;
        assert_eq!(feature_array_size(0), Some((0, 0)));
        assert_eq!(
            feature_array_size(max as usize),
            Some((max, max * FEATURE_SIZE))
        );
        assert_eq!(feature_array_size(max as usize + 1), None);
        #[cfg(target_pointer_width = "64")]
        assert_eq!(feature_array_size(u32::MAX as usize + 1), None);
    }
}
