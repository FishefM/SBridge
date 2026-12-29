#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| a != "--minimized")
        .collect();
    if !args.is_empty() {
        let code = sbridge_app_lib::cli::run_from_args(args);
        std::process::exit(code);
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("[sbridge] Esperando sesión gráfica (WAYLAND_DISPLAY/DISPLAY no definidos).");
        std::process::exit(1);
    }
    sbridge_app_lib::run();
}
