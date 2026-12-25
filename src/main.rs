use strata_files::{args, ui};

const HELP: &str = "Usage: strata-files [FOLDER | FILE | ADDRESS]...

Opens each folder in a tab of a new window, or the home folder. A file opens the folder it's in.
Addresses can be file:// ones, recent:, starred: and trash:.

  -h, --help     Show this
  -V, --version  Show the version";

fn main() {
    match std::env::args_os().nth(1).as_deref().and_then(|a| a.to_str()) {
        Some("-h" | "--help") => return println!("{HELP}"),
        Some("-V" | "--version") => return println!("strata-files {}", env!("CARGO_PKG_VERSION")),
        _ => {}
    }
    // Left alone, the memory that each worker thread is done with stays with it.
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 4)
    };
    rune::set_app_id(ui::APP_ID);
    // One process serves every window: a second launch opens its window in the first.
    if !rune::is_headless() && !rune::single_instance(ui::APP_ID) {
        return;
    }
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let cwd = std::env::current_dir().ok();
    let start = if rune::is_headless() { Vec::new() } else { args::places(&args, cwd.as_deref()) };
    #[cfg(debug_assertions)]
    let scenes = ui::scenes::ALL;
    #[cfg(not(debug_assertions))]
    let scenes = &[];
    ui::window(start, scenes).run();
}
