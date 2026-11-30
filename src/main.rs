fn main() {
    if silent_fleet::run().is_err() {
        std::process::exit(1);
    }
}
