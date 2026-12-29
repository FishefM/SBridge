#[cfg(any(target_os = "linux", target_os = "windows"))]
use sbridge_core::MouseButton;
use sbridge_core::PointerAction;

/// Executes a remote pointer/trackpad action on the local PC (Linux or Windows).
pub fn execute_pointer_action(action: PointerAction) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        execute_linux(action)
    }
    #[cfg(target_os = "windows")]
    {
        execute_windows(action)
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = action;
        Err("El control de puntero solo está disponible en PC (Linux / Windows)".to_string())
    }
}

#[cfg(target_os = "linux")]
fn run_cmd(program: &str, args: &[String]) -> bool {
    std::process::Command::new(program)
        .args(args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn is_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE")
            .map(|v| v.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn execute_linux(action: PointerAction) -> Result<(), String> {
    let wayland = is_wayland();
    let ok = match action {
        PointerAction::Move { dx, dy } => {
            if dx == 0 && dy == 0 {
                return Ok(());
            }
            let xdo_args = vec![
                "mousemove_relative".to_string(),
                "--".to_string(),
                dx.to_string(),
                dy.to_string(),
            ];
            let ydo_args = vec![
                "mousemove".to_string(),
                "--".to_string(),
                dx.to_string(),
                dy.to_string(),
            ];
            if wayland {
                run_cmd("ydotool", &ydo_args) || run_cmd("xdotool", &xdo_args)
            } else {
                run_cmd("xdotool", &xdo_args) || run_cmd("ydotool", &ydo_args)
            }
        }
        PointerAction::Click { button } => {
            let (xdo_btn, ydo_btn) = match button {
                MouseButton::Left => ("1", "0xC0"),
                MouseButton::Right => ("3", "0xC1"),
                MouseButton::Middle => ("2", "0xC2"),
            };
            let xdo_args = vec!["click".to_string(), xdo_btn.to_string()];
            let ydo_args = vec!["click".to_string(), ydo_btn.to_string()];
            if wayland {
                run_cmd("ydotool", &ydo_args) || run_cmd("xdotool", &xdo_args)
            } else {
                run_cmd("xdotool", &xdo_args) || run_cmd("ydotool", &ydo_args)
            }
        }
        PointerAction::ButtonDown { button } => {
            let (xdo_btn, ydo_btn) = match button {
                MouseButton::Left => ("1", "0x40"),
                MouseButton::Right => ("3", "0x41"),
                MouseButton::Middle => ("2", "0x42"),
            };
            let xdo_args = vec!["mousedown".to_string(), xdo_btn.to_string()];
            let ydo_args = vec!["click".to_string(), ydo_btn.to_string()];
            if wayland {
                run_cmd("ydotool", &ydo_args) || run_cmd("xdotool", &xdo_args)
            } else {
                run_cmd("xdotool", &xdo_args) || run_cmd("ydotool", &ydo_args)
            }
        }
        PointerAction::ButtonUp { button } => {
            let (xdo_btn, ydo_btn) = match button {
                MouseButton::Left => ("1", "0x80"),
                MouseButton::Right => ("3", "0x81"),
                MouseButton::Middle => ("2", "0x82"),
            };
            let xdo_args = vec!["mouseup".to_string(), xdo_btn.to_string()];
            let ydo_args = vec!["click".to_string(), ydo_btn.to_string()];
            if wayland {
                run_cmd("ydotool", &ydo_args) || run_cmd("xdotool", &xdo_args)
            } else {
                run_cmd("xdotool", &xdo_args) || run_cmd("ydotool", &ydo_args)
            }
        }
        PointerAction::Scroll { dx, dy } => {
            if dx == 0 && dy == 0 {
                return Ok(());
            }
            let ydo_args = vec![
                "mousemove".to_string(),
                "-w".to_string(),
                "--".to_string(),
                dx.to_string(),
                (-dy).to_string(),
            ];
            let run_xdo_scroll = || {
                let mut any_ok = true;
                if dy != 0 {
                    let btn = if dy < 0 { "4" } else { "5" };
                    let repeat = dy.unsigned_abs().clamp(1, 10).to_string();
                    any_ok &= run_cmd(
                        "xdotool",
                        &[
                            "click".to_string(),
                            "--repeat".to_string(),
                            repeat,
                            btn.to_string(),
                        ],
                    );
                }
                if dx != 0 {
                    let btn = if dx < 0 { "6" } else { "7" };
                    let repeat = dx.unsigned_abs().clamp(1, 10).to_string();
                    any_ok &= run_cmd(
                        "xdotool",
                        &[
                            "click".to_string(),
                            "--repeat".to_string(),
                            repeat,
                            btn.to_string(),
                        ],
                    );
                }
                any_ok
            };
            if wayland {
                run_cmd("ydotool", &ydo_args) || run_xdo_scroll()
            } else {
                run_xdo_scroll() || run_cmd("ydotool", &ydo_args)
            }
        }
    };

    if ok {
        Ok(())
    } else {
        Err("No se encontró una herramienta compatible (ydotool / xdotool)".to_string())
    }
}

#[cfg(target_os = "windows")]
fn execute_windows(action: PointerAction) -> Result<(), String> {
    use std::mem::{size_of, ManuallyDrop};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MouseInput {
        dx: i32,
        dy: i32,
        mouse_data: u32,
        dw_flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    union InputUnion {
        mi: ManuallyDrop<MouseInput>,
    }

    #[repr(C)]
    struct Input {
        r#type: u32,
        union_: InputUnion,
    }

    #[link(name = "user32")]
    extern "system" {
        fn SendInput(c_inputs: u32, p_inputs: *const Input, cb_size: i32) -> u32;
    }

    const INPUT_MOUSE: u32 = 0;
    const MOUSEEVENTF_MOVE: u32 = 0x0001;
    const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
    const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
    const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
    const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
    const MOUSEEVENTF_MIDDLEDOWN: u32 = 0x0020;
    const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
    const MOUSEEVENTF_WHEEL: u32 = 0x0800;
    const MOUSEEVENTF_HWHEEL: u32 = 0x1000;

    fn send_mouse(events: &[MouseInput]) -> Result<(), String> {
        if events.is_empty() {
            return Ok(());
        }
        let inputs: Vec<Input> = events
            .iter()
            .copied()
            .map(|mi| Input {
                r#type: INPUT_MOUSE,
                union_: InputUnion {
                    mi: ManuallyDrop::new(mi),
                },
            })
            .collect();
        let sent = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<Input>() as i32,
            )
        };
        if sent == 0 {
            return Err(format!(
                "SendInput falló: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }

    fn mouse_event_item(dw_flags: u32, dx: i32, dy: i32, mouse_data: u32) -> MouseInput {
        MouseInput {
            dx,
            dy,
            mouse_data,
            dw_flags,
            time: 0,
            dw_extra_info: 0,
        }
    }

    match action {
        PointerAction::Move { dx, dy } => {
            if dx != 0 || dy != 0 {
                send_mouse(&[mouse_event_item(MOUSEEVENTF_MOVE, dx, dy, 0)])?;
            }
        }
        PointerAction::Click { button } => {
            let (down, up) = match button {
                MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
                MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
                MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            };
            send_mouse(&[
                mouse_event_item(down, 0, 0, 0),
                mouse_event_item(up, 0, 0, 0),
            ])?;
        }
        PointerAction::ButtonDown { button } => {
            let down = match button {
                MouseButton::Left => MOUSEEVENTF_LEFTDOWN,
                MouseButton::Right => MOUSEEVENTF_RIGHTDOWN,
                MouseButton::Middle => MOUSEEVENTF_MIDDLEDOWN,
            };
            send_mouse(&[mouse_event_item(down, 0, 0, 0)])?;
        }
        PointerAction::ButtonUp { button } => {
            let up = match button {
                MouseButton::Left => MOUSEEVENTF_LEFTUP,
                MouseButton::Right => MOUSEEVENTF_RIGHTUP,
                MouseButton::Middle => MOUSEEVENTF_MIDDLEUP,
            };
            send_mouse(&[mouse_event_item(up, 0, 0, 0)])?;
        }
        PointerAction::Scroll { dx, dy } => {
            let mut events = Vec::new();
            if dy != 0 {
                // Positive dy = scroll down, which is negative wheel delta in Win32.
                events.push(mouse_event_item(
                    MOUSEEVENTF_WHEEL,
                    0,
                    0,
                    (-dy.saturating_mul(120)) as u32,
                ));
            }
            if dx != 0 {
                events.push(mouse_event_item(
                    MOUSEEVENTF_HWHEEL,
                    0,
                    0,
                    dx.saturating_mul(120) as u32,
                ));
            }
            send_mouse(&events)?;
        }
    }
    Ok(())
}
