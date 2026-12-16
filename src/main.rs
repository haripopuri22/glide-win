fn main() {
    if glide::is_version_request(std::env::args().skip(1)) {
        println!("{}", glide::version_line());
        return;
    }
    std::process::exit(freefall_windows::main());
}
