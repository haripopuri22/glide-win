use glide::cli::{self, Request};

fn main() {
    // First, while this is the only thread: the flag must not pass on to
    // any app a task opens.
    glide::session::take_memory_from_tray();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match cli::parse(&args) {
        Ok(Request::Version) => {
            println!("{}", glide::version_line());
            0
        }
        Ok(Request::Brain { python, model }) => glide::run_brain::run(python, model),
        Ok(Request::Mic { seconds, out }) => glide::mic_test::run(seconds, out),
        Ok(Request::Talk { speech, client }) => glide::run_talk::run(&speech, &client),
        Ok(Request::App { client }) => glide::run_app::run(&client),
        Ok(Request::Live { args }) => glide::run_live::run(&args),
        Ok(Request::Mcp { python }) => glide::run_mcp::run(python),
        Ok(Request::Doctor) => glide::doctor::run(),
        Ok(Request::Key(action)) => glide::run_key::run(&action),
        Ok(Request::Client) => glide::run_typed::run(&args),
        Err(usage) => {
            eprintln!("{usage}");
            2
        }
    };
    std::process::exit(code);
}
