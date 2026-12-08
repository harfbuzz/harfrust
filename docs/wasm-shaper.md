# The WebAssembly shaper in HarfRust

HarfBuzz has an optional shaper that runs a font's own shaping engine from a
`Wasm` table. HarfRust provides experimental support for it behind the opt-in
`wasm` feature.

```toml
harfrust = { version = "0.16.2", features = ["wasm"] }
```

When the feature is enabled, a font's embedded module is used when it is
asked for. The shaper is chosen by [`ShapeOptions::shapers`], an ordered list
that defaults to `[Shaper::Ot]`; pass `[Shaper::Wasm, Shaper::Ot]` to run the
module of a font that has one and leave the rest to OpenType, as HarfBuzz
does. This keeps the OpenType shaper the default for callers who never asked
for the feature, and makes running a module an explicit choice rather than a
side effect of caching plans.

```rust
let options = ShapeOptions::new().shapers(&[Shaper::Wasm, Shaper::Ot]);
```

The `hr-shape` tool exposes the same choice: `--shapers=wasm,ot` tries the
module first and leaves the rest to OpenType, `--shapers=wasm` alone insists on
it, and `--list-shapers` prints the shapers the build supports.

A supplied `ShapePlan` records the shaper it was built for, and that shaper is
used instead of the list.

## Embedding a WebAssembly host

The host needs to run untrusted `wasm32` code, call back into the shaper, and
still build on constrained targets. In particular, a HarfRust build with the
feature enabled must itself compile to `wasm32-unknown-unknown`.

| Host | Pure Rust | `no_std` | Runs on `wasm32` | Notes |
| - | - | - | - | - |
| [`wasmi`](https://crates.io/crates/wasmi) | yes | yes | yes | Interpreter, fuel metering, deterministic, audited. **Chosen.** |
| `wasmtime` | no | no | no | JIT, native only. |
| `wasmer` | no | no | no | JIT, native only. |
| `wasm-micro-runtime` | no | yes | no | C library used by HarfBuzz; adds a C toolchain and an interpreter/JIT per platform. |

Harfbuzz's protocol passes only `i32` tokens and pointers, so reference types
are not needed. `wasmi` is used with `default-features = false` and
`prefer-btree-collections`, which avoids a random source requirement and keeps
the build `no_std`-friendly, plus `auto-dispatch`, which decides how the
interpreter moves from one instruction to the next. Its usual dispatch calls
the handler of the next instruction and returns its result, which costs a
native stack frame for every guest instruction unless the compiler makes it a
sibling call. `auto-dispatch` lets wasmi fall back to its loop dispatch when
that cannot be relied on — an unoptimized build, a target without verified
tail calls (including `wasm32` without the `tail-call` proposal) — instead of
overflowing the stack on a module of any length. Only an optimized build of a
target that can tail-call gets the faster dispatch.

The module is compiled once per font and cached in the shared shaping cache
(`LayoutCache`). The instance it is instantiated into is kept there too: a
call takes it, shapes the buffer and leaves it for the next call, as HarfBuzz
keeps an instance on the face. The guest's linear memory, the pages the host
took from it, its globals and what `shape_plan_create` returned therefore
survive between calls, and the module starts up once rather than once per
buffer. A call that fails drops the instance instead of keeping it, since
what a guest leaves after a trap is not known to be sound, and a second call
running at the same time on the same font gets an instance of its own.

Guest linear memory is accessed through `Memory::read`/`write`. The host allocates the
blocks it hands the module — the arrays a copy function fills in, and the
features passed to `shape` — from pages it adds above the memory the guest has
already grown. The host tracks blocks by offset and free blocks by size. It
keeps both indices outside guest memory so they stay valid when memory grows.
A block the module returns
with `blob_free`, `coords_free`, `glyph_outline_free`, `features_free` or
`buffer_contents_free` is handed out again before more pages are taken. Pages
are taken four at a time, or as many as a larger block needs, and a module with
little room left gets only the pages it asks for. Reuse counts here: the
blocks a call frees are the ones the next call takes.

The buffer travels as the guest's arrays hold it: one write for the infos and
one for the positions, and one read for each on the way back, where HarfBuzz
copies the buffer's own arrays with `hb_memcpy`.

Keeping the instance is what brings the host within reach of HarfBuzz's
numbers. A module that only delegates to `shape_with("ot")` took about 43 µs
per call with an instance made for each one, against 6.5 µs for the same font
shaped by OpenType alone; keeping the instance brings that to about 9.5 µs
against 6.3 µs, a ratio of 1.5 where it was 6.7. What remains is the guest's
interpretation, not setup: the instance's memory is allocated, zeroed and
filled from the module's data segments once per font, the linker is built
once, and `shape_plan_create` runs once.

Verify self-hosting with:

```sh
cargo check -p harfrust --no-default-features --features libm,wasm \
    --target wasm32-unknown-unknown
```

## Host API

The module may export `shape_plan_create`, `shape` and `shape_plan_destroy`,
and imports the standard HarfBuzz host functions from the `env` module:

- common: `script_get_horizontal_direction`
- buffer: `buffer_copy_contents`, `buffer_set_contents`,
  `buffer_contents_realloc`, `buffer_contents_free`, `buffer_get_direction`,
  `buffer_get_script`, `buffer_reverse`, `buffer_reverse_clusters`
- face: `face_create`, `face_copy_table`, `face_get_upem`, `face_destroy`
- font: `font_create`, `font_destroy`, `font_get_face`, `font_get_scale`,
  `font_get_glyph`, `font_get_glyph_h_advance`, `font_get_glyph_v_advance`,
  `font_get_glyph_extents`, `font_glyph_to_string`, `font_copy_coords`,
  `font_set_coords`, `font_copy_glyph_outline`
- outline/blob/coords: `glyph_outline_free`, `blob_free`, `coords_free`
- shaping: `shape_with` (the `ot` shaper), `feature_copy_contents`,
  `features_free`
- debug: `debugprint` through `debugprint4` (output in debug builds only)

Unknown function imports (for example wasm-bindgen helpers) are bound to
zero-returning stubs so that modules which never call them still instantiate.

The copy functions — `buffer_copy_contents`, `face_copy_table`,
`font_copy_coords` and `font_copy_glyph_outline` — write back how much they
copied. A module can pass the size of its arrays and read back what was used,
as HarfBuzz does. A table the face does not have is copied as an empty blob,
so a module probing for an optional table sees a length of 0 rather than a
failure. `font_glyph_to_string` always writes a string, naming a glyph the
font does not name `gidN`.

Fonts the module creates share their face's data and parsed tables, so
`font_create` copies nothing.

## Limits

A font's module is not trusted. Its instance is made once, and every `shape`
call is given:

- **Fuel.** 2^27, plus 3 × 2^21 for each item in the buffer. wasmi takes one
  unit for each of its instructions, and one for every 64 bytes that growing
  or copying memory touches. Host functions charge the same account for the
  work they do for the module: 64 for the call, and more where the work grows
  with a size, such as one for every eight bytes copied, 4096 for a glyph
  drawn plus 64 for each of its points, and 4096 for each item `shape_with`
  shapes. The account is refilled for each call, so the start function and
  `shape_plan_create` spend the first call's fuel.
- **Memory.** 32 MiB, plus twice the size of the font, plus 128 times the
  size of the buffer's contents. The data of the faces that the module
  creates, which the host holds, counts against the same allowance, and a
  module may hold 256 faces and fonts at once. What a destroyed face held goes
  back to the allowance, and its token is not handed out again. An instance keeps the memory earlier
  calls grew, so its allowance is the largest one any of its calls asked for:
  the call that follows a large buffer is not denied room the memory already
  has.
- **Buffer length.** The per-text limits that HarfBuzz installs around every
  shaper: 512 items for each item the module was given, and never fewer than
  65536. `buffer_set_contents` refuses a longer buffer. `shape_with` puts the
  limits back afterwards, because the OpenType shaper it delegates to resets
  them on its way out.

A module that runs out of fuel traps, and `shape` returns
`ShapeError::WasmShapingFailed`. A request for more memory than the allowance
is refused.

The font falls back to the OpenType shaper only for what the host can tell
before any guest code runs: no `Wasm` table, a table that is not a module or
uses a feature the engine lacks, no `shape` export with the ABI's signature, no
exported `memory`, or an import that is not a function. Those are checked once,
when the module is compiled for the font's cache. Everything after that point —
a start function that traps or does not return, a `shape` call that traps or
returns zero, a `shape_plan_create` that traps — has already run guest code, so
it fails the shaping instead of silently leaving the buffer to OpenType.

The numbers are those of HarfBuzz's WebAssembly shaper (`hb-limits.hh`), with
the fuel per item scaled by one and a half: wasmi takes 1.1 to 1.4 times as
much fuel as wasm-micro-runtime counts instructions for the same module.

## Differences from the HarfBuzz host

- `font_set_coords` works for fonts created by the guest. The root font is
  borrowed immutably, so setting its coordinates reports failure; create a face
  and a font from it instead.
- `shape_with` supports the `ot` shaper. HarfBuzz can also delegate to other
  compiled-in shapers (for example Graphite); HarfRust has no such shaper.
- A `Wasm` table is discovered for SFNT fonts backed by a blob. Fonts built
  from a read-fonts `TableFunction` cannot expose arbitrary tables yet, so they
  fall back to OpenType shaping.
- If the module runs but `shape` traps or returns zero, shaping returns
  `ShapeError::WasmShapingFailed`. HarfBuzz retries once before giving up.
- A `shape_plan_create` export that traps, or whose result cannot be called,
  fails the shaping, as it does in HarfBuzz. A module without the export is
  called with plan token 0. The plan is made once per font, as HarfBuzz makes
  it once per face, and every call into the module is given it.
- `face_destroy` and `font_destroy` free a face or font the guest created,
  and its token names nothing afterwards. The instance is kept either way, so
  a module that holds a token in a global or its plan still has what it names
  until it frees it.
- Callbacks set on the shaping font with `ShaperFont::set_font_funcs` are not
  visible to the module: its questions about the root font are answered from
  the font's own tables. The host functions a store is given have to be
  `'static`, so an instance kept in the font's cache cannot hold a reference
  the caller lends it; HarfBuzz passes the `hb_font_t` itself, callbacks
  included. Shaping the same text with OpenType honours them, and with a
  module does not.
- `font_copy_glyph_outline` draws through read-fonts' outline support and
  ignores custom `FontFuncs` draw callbacks, which HarfRust does not have.
- HarfBuzz gives host work an allowance of its own, the size of its
  instruction limit; here it comes out of the same fuel. HarfBuzz cannot give
  a call more than 2^31 instructions, which its runtime counts in an `int`;
  there is no such ceiling here.
- HarfBuzz does not run a module that imports functions other than the host
  API, has a start function, or exports an allocator, because its runtime
  would run code for such a module that cannot be limited. None of that
  applies here: unknown imports get stubs, the start function runs on the
  call's fuel, and the host never runs the module's allocator.

## Testing

`harfrust/tests/wasm.rs` installs hand-written `.wat` modules into a normal
font and checks:

- codepoint-to-glyph mapping and default advances,
- `shape_with("ot")` followed by buffer post-processing,
- the shaper list: OpenType by default even for a font with a module, falling
  through to the next shaper when a font has no module, and
  `ShapeError::ShaperUnavailable` when no listed shaper can shape the font,
- face, table, glyph name, extents, variation and outline queries,
- features passed to the module, right-to-left input, `buffer_contents_realloc`,
  `font_set_coords` on a font the module created, the plan token its `shape`
  is given, and the refusals that leave a font to OpenType: no `shape` export,
  no memory, and an empty buffer,
- the failure paths: a start function that traps, a `shape_plan_create` that
  traps, and a start function that changes the buffer only being run when the
  module is one that can run at all,
- what the instance carries between calls: a module that counts its `shape`
  calls shows the second call the first one's count, and the instance a failed
  call leaves is not the one the next call gets,
- the host API's smaller promises: a missing table copied as an empty blob, a
  glyph with no name written as `gidN`, a font made from the root face, and a
  thousand outline copies and frees leaving the module's memory where it
  started,
- the limits: a module that loops, one that takes memory until refused, one
  that has the host copy a table a hundred thousand times, one that creates
  fonts until refused, one that asks the buffer for more items than the call
  allows, and one that asks again after `shape_with`.

`harfrust/tests/fonts/wasm` holds three of HarfBuzz's test fonts, whose modules
are compiled from C against `hb-wasm-api.h`: one imports a function nothing
provides and never calls it, one answers with values chosen by the first
character and is used here for a `shape` that returns false, and one copies and
frees the font's coordinates two hundred thousand times. Those exercise the same
host API through a real toolchain's output rather than hand-written `.wat`.

The same host was also exercised with a real `wasm-bindgen` guest built from
HarfBuzz's `harfbuzz-wasm` crate.
