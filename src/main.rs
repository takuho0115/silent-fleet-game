fn main() {
    silent_fleet::run().unwrap_or_else(|_| std::process::exit(1));
}
