fn main() {
    if let Err(err) = hr_info::try_main() {
        eprintln!("{err}");
        std::process::exit(1);
    }
}
