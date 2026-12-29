use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sbridge_core::{
    collect_files, current_platform, discover_peers, encode_base64, load_or_create_identity,
    local_hostname, pair_with_peer, probe_peer, push_clipboard, push_clipboard_image, send_files,
    send_notification_with_priority, LocalIdentity, NotificationPriority, TrustedPeer,
    TrustedPeerStore, DEFAULT_PORT,
};
use uuid::Uuid;

use crate::clipboard;
use crate::network;
use crate::peer_cache::{load_peer_addrs, push_unique_addr, record_peer_addr, save_peer_addrs};
use crate::relay::{send_files_via_fcm_relay, send_push_via_fcm_relay};

fn app_data_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("com.sbridge.app");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(".local/share/com.sbridge.app");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            if !appdata.trim().is_empty() {
                return PathBuf::from(appdata).join("com.sbridge.app");
            }
        }
    }
    sbridge_core::default_data_dir()
}

fn load_default_peer_id(data_dir: &Path) -> Option<Uuid> {
    let raw = std::fs::read_to_string(data_dir.join("default_peer.txt")).ok()?;
    Uuid::parse_str(raw.trim()).ok()
}

fn save_default_peer_id(data_dir: &Path, peer_id: Option<Uuid>) -> Result<(), String> {
    let path = data_dir.join("default_peer.txt");
    match peer_id {
        Some(id) => {
            std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
            std::fs::write(path, id.to_string()).map_err(|e| e.to_string())
        }
        None => {
            if path.exists() {
                let _ = std::fs::remove_file(path);
            }
            Ok(())
        }
    }
}

fn resolve_device<'a>(
    peers: &'a [TrustedPeer],
    selector: Option<&str>,
    default_peer_id: Option<Uuid>,
) -> Result<&'a TrustedPeer, String> {
    if peers.is_empty() {
        return Err("No hay dispositivos emparejados. Empareja uno primero desde la app.".to_string());
    }
    let Some(sel) = selector else {
        if let Some(def_id) = default_peer_id {
            if let Some(p) = peers.iter().find(|p| p.id == def_id) {
                return Ok(p);
            }
        }
        if peers.len() == 1 {
            return Ok(&peers[0]);
        }
        return Err("Debes especificar un dispositivo con -d <índice|nombre|id> o fijar uno principal en la app. Usa --list para verlos.".to_string());
    };

    if let Ok(idx) = sel.parse::<usize>() {
        if idx >= 1 && idx <= peers.len() {
            return Ok(&peers[idx - 1]);
        }
        return Err(format!("Índice de dispositivo inválido: {idx} (hay {} emparejado(s))", peers.len()));
    }

    if let Ok(uuid) = Uuid::parse_str(sel) {
        if let Some(p) = peers.iter().find(|p| p.id == uuid) {
            return Ok(p);
        }
    }

    let lower = sel.to_lowercase();
    peers
        .iter()
        .find(|p| p.name.to_lowercase() == lower || p.name.to_lowercase().contains(&lower))
        .ok_or_else(|| format!("No se encontró ningún dispositivo emparejado que coincida con '{sel}'."))
}

async fn probe_first_reachable(
    candidates: &[SocketAddr],
    identity: &LocalIdentity,
    target_id: Uuid,
    timeout: Duration,
) -> Option<SocketAddr> {
    if candidates.is_empty() {
        return None;
    }
    let mut set = tokio::task::JoinSet::new();
    for &sock in candidates {
        let id_clone = identity.clone();
        set.spawn(async move {
            probe_peer(sock, &id_clone, timeout)
                .await
                .ok()
                .filter(|dev| dev.id == target_id)
                .map(|_| sock)
        });
    }
    while let Some(res) = set.join_next().await {
        if let Ok(Some(reachable)) = res {
            return Some(reachable);
        }
    }
    None
}

async fn discover_peer_addr(
    data_dir: &Path,
    identity: &LocalIdentity,
    target_id: Uuid,
) -> Result<SocketAddr, String> {
    let local_id = identity.device.id;
    let mdns_fut = tokio::task::spawn_blocking(move || {
        discover_peers(Some(local_id), Duration::from_secs(3))
    });
    let ts_fut = network::discover_tailscale_peers(identity);
    let (mdns_res, ts_peers) = tokio::join!(mdns_fut, ts_fut);

    let mut peers = mdns_res
        .map_err(|e| e.to_string())
        .and_then(|r| r.map_err(|e| e.to_string()))?;
    for tp in ts_peers {
        if let Some(existing) = peers.iter_mut().find(|p| p.id == tp.id) {
            for ip in tp.addrs {
                if !existing.addrs.contains(&ip) {
                    existing.addrs.push(ip);
                }
            }
        } else {
            peers.push(tp);
        }
    }

    let mut addrs = load_peer_addrs(data_dir);
    let mut target_candidates: Vec<SocketAddr> = Vec::new();
    for p in &peers {
        let entry = addrs.entry(p.id).or_default();
        for ip in &p.addrs {
            let sock = SocketAddr::new(*ip, p.port);
            push_unique_addr(entry, sock, false);
            if p.id == target_id {
                push_unique_addr(&mut target_candidates, sock, false);
            }
        }
    }
    save_peer_addrs(data_dir, &addrs);

    if let Some(reachable) =
        probe_first_reachable(&target_candidates, identity, target_id, Duration::from_millis(1800))
            .await
    {
        record_peer_addr(data_dir, target_id, reachable);
        return Ok(reachable);
    }

    target_candidates.into_iter().next().ok_or_else(|| {
        "Dispositivo no encontrado en la red LAN ni por VPN/Tailscale. Asegúrate de que SBridge esté abierto en el otro dispositivo.".to_string()
    })
}

async fn resolve_peer_addr(
    data_dir: &Path,
    identity: &LocalIdentity,
    peer: &TrustedPeer,
) -> Result<SocketAddr, String> {
    let mut candidates: Vec<SocketAddr> = load_peer_addrs(data_dir)
        .remove(&peer.id)
        .unwrap_or_default();
    for ip_str in &peer.addrs {
        if let Ok(ip) = ip_str.parse::<IpAddr>() {
            push_unique_addr(&mut candidates, SocketAddr::new(ip, DEFAULT_PORT), false);
        }
    }

    if let Some(reachable) =
        probe_first_reachable(&candidates, identity, peer.id, Duration::from_millis(1800)).await
    {
        record_peer_addr(data_dir, peer.id, reachable);
        return Ok(reachable);
    }

    discover_peer_addr(data_dir, identity, peer.id).await
}

fn use_ansi_color() -> bool {
    use std::io::IsTerminal;
    std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none()
}

fn print_help() {
    let (r, b, d, c, y, g) = if use_ansi_color() {
        ("\x1b[0m", "\x1b[1m", "\x1b[2m", "\x1b[36m", "\x1b[33m", "\x1b[32m")
    } else {
        ("", "", "", "", "", "")
    };
    let ver = env!("CARGO_PKG_VERSION");

    println!(
        "{b}{c}SBridge{r} {d}v{ver}{r} — Puente LAN y Tailscale entre dispositivos\n\
         \n\
         {b}USO{r}\n\
         \x20 {g}sbridge-app{r} {d}[OPCIÓN]{r}\n\
         \x20 {d}Sin argumentos inicia la interfaz gráfica.{r}\n\
         \n\
         {b}DISPOSITIVOS{r}\n\
         \x20 {c}-l, --list{r}                      Lista dispositivos emparejados y su estado\n\
         \x20 {c}    --scan{r}                      Busca dispositivos SBridge en LAN y Tailscale\n\
         \x20 {c}    --pair{r} {y}<ip:puerto|nombre>{r}  Empareja con un dispositivo cercano\n\
         \x20 {c}    --default{r} {y}<#|nombre|uuid|none>{r} Selecciona el dispositivo principal\n\
         \n\
         {b}ACCIONES{r}\n\
         \x20 {c}    --push{r} {y}-t <título> -c <txt>{r} Envía una notificación push\n\
         \x20 {c}    --clipboard{r} {d}[-c <texto>]{r}    Envía el portapapeles actual (o <texto>)\n\
         \x20 {c}    --sync{r}                      Activa sincronización continua de portapapeles\n\
         \x20 {c}    --unsync{r}                    Desactiva la sincronización de portapapeles\n\
         \x20 {c}    --send{r} {y}<archivo...>{r}         Envía uno o más archivos\n\
         \n\
         {b}OPCIONES{r}\n\
         \x20 {c}-d, --device{r} {y}<#|nombre|uuid>{r}    Dispositivo destino (opcional si hay principal)\n\
         \x20 {c}-t{r} {y}<título>{r}                     Título para --push\n\
         \x20 {c}-c{r} {y}<texto>{r}                      Contenido para --push o --clipboard\n\
         \x20 {c}-p, --priority{r} {y}<low|normal|high|urgent>{r}  Prioridad para --push\n\
         \x20 {c}    --silent{r}                    Atajo de --priority low\n\
         \x20 {c}-h, --help{r}                      Muestra esta ayuda\n\
         \n\
         {b}EJEMPLOS{r}\n\
         \x20 {d}${r} sbridge-app -l\n\
         \x20 {d}${r} sbridge-app --push -t \"Build\" -c \"APK listo\" -p high\n\
         \x20 {d}${r} sbridge-app --send foto.png -d 1\n\
         \x20 {d}${r} sbridge-app --clipboard -c \"Hola mundo\""
    );
}

#[derive(Debug, PartialEq, Eq)]
enum CliAction {
    Help,
    List,
    Scan,
    Pair {
        target: String,
    },
    SetDefault {
        target: String,
    },
    Push {
        title: Option<String>,
        body: String,
        device: Option<String>,
        priority: NotificationPriority,
    },
    Clipboard {
        text: Option<String>,
        device: Option<String>,
    },
    Sync {
        device: Option<String>,
    },
    Unsync,
    Send {
        files: Vec<PathBuf>,
        device: Option<String>,
    },
}

fn parse_args(args: &[String]) -> Result<CliAction, String> {
    let mut mode: Option<&str> = None;
    let mut title: Option<String> = None;
    let mut content: Option<String> = None;
    let mut device: Option<String> = None;
    let mut priority = NotificationPriority::Normal;
    let mut files: Vec<PathBuf> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => return Ok(CliAction::Help),
            "-l" | "--list" => return Ok(CliAction::List),
            "--scan" => return Ok(CliAction::Scan),
            "--pair" => {
                i += 1;
                let val = args.get(i).ok_or("Falta la IP:puerto o nombre para --pair")?;
                return Ok(CliAction::Pair {
                    target: val.clone(),
                });
            }
            "--default" | "--set-default" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or("Falta el dispositivo (#, nombre, uuid o 'none') para --default")?;
                return Ok(CliAction::SetDefault {
                    target: val.clone(),
                });
            }
            "--push" => mode = Some("push"),
            "--clipboard" | "--clip" => mode = Some("clipboard"),
            "--sync" => mode = Some("sync"),
            "--unsync" => return Ok(CliAction::Unsync),
            "--send" => mode = Some("send"),
            "-t" | "--title" => {
                i += 1;
                let val = args.get(i).ok_or("Falta el valor para -t / --title")?;
                title = Some(val.clone());
            }
            "-c" | "--content" | "--body" => {
                i += 1;
                let val = args.get(i).ok_or("Falta el valor para -c / --content")?;
                content = Some(val.clone());
            }
            "-d" | "--device" => {
                i += 1;
                let val = args.get(i).ok_or("Falta el valor para -d / --device")?;
                device = Some(val.clone());
            }
            "-p" | "--priority" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or("Falta el valor para -p / --priority (low|normal|high|urgent)")?;
                priority = NotificationPriority::parse(val).ok_or_else(|| {
                    format!("Prioridad inválida '{val}'. Usa: low, normal, high o urgent.")
                })?;
            }
            "--silent" => {
                priority = NotificationPriority::Low;
            }
            other if other.starts_with('-') => {
                return Err(format!("Opción desconocida: {other}. Usa --help para ver las opciones."));
            }
            positional => {
                files.push(PathBuf::from(positional));
            }
        }
        i += 1;
    }

    match mode {
        Some("push") => {
            let body = content.ok_or("Falta el contenido de la notificación (-c \"mensaje\")")?;
            Ok(CliAction::Push {
                title,
                body,
                device,
                priority,
            })
        }
        Some("clipboard") => Ok(CliAction::Clipboard {
            text: content,
            device,
        }),
        Some("sync") => Ok(CliAction::Sync { device }),
        Some("send") => {
            if files.is_empty() {
                return Err("Debes indicar al menos un archivo después de --send".to_string());
            }
            Ok(CliAction::Send { files, device })
        }
        _ => Err("Debes indicar una acción (--push, --clipboard, --send o --list). Usa --help.".to_string()),
    }
}

pub fn run_from_args(args: Vec<String>) -> i32 {
    let action = match parse_args(&args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Error: {e}");
            return 2;
        }
    };

    if matches!(action, CliAction::Help) {
        print_help();
        return 0;
    }

    let data_dir = app_data_dir();
    let identity = match load_or_create_identity(&data_dir, &local_hostname(), current_platform()) {
        Ok(id) => id,
        Err(e) => {
            eprintln!("Error cargando identidad: {e}");
            return 1;
        }
    };
    let mut store = match TrustedPeerStore::load(&data_dir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Error cargando dispositivos emparejados: {e}");
            return 1;
        }
    };

    if matches!(action, CliAction::List) {
        let peers = store.list();
        if peers.is_empty() {
            println!("No hay dispositivos emparejados.");
            return 0;
        }
        let mut addrs = load_peer_addrs(&data_dir);
        let default_id = load_default_peer_id(&data_dir);

        let rt = tokio::runtime::Runtime::new().ok();
        let mut results: Vec<(usize, &TrustedPeer, Option<SocketAddr>, Vec<SocketAddr>)> =
            Vec::with_capacity(peers.len());

        let probe_futures = peers.iter().enumerate().map(|(idx, p)| {
            let mut candidates: Vec<SocketAddr> =
                addrs.get(&p.id).cloned().unwrap_or_default();
            for ip_str in &p.addrs {
                if let Ok(ip) = ip_str.parse::<IpAddr>() {
                    push_unique_addr(&mut candidates, SocketAddr::new(ip, DEFAULT_PORT), false);
                }
            }
            (idx, p, candidates)
        });

        let collected: Vec<_> = probe_futures.collect();
        let reachable_map: HashMap<Uuid, SocketAddr> = if let Some(ref rt) = rt {
            rt.block_on(async {
                let mut set = tokio::task::JoinSet::new();
                for &(_idx, p, ref candidates) in &collected {
                    if candidates.is_empty() {
                        continue;
                    }
                    let id_clone = identity.clone();
                    let target_id = p.id;
                    let cands = candidates.clone();
                    set.spawn(async move {
                        let reach = probe_first_reachable(
                            &cands,
                            &id_clone,
                            target_id,
                            Duration::from_millis(1200),
                        )
                        .await;
                        (target_id, reach)
                    });
                }
                let mut map = HashMap::new();
                while let Some(res) = set.join_next().await {
                    if let Ok((id, Some(sock))) = res {
                        map.insert(id, sock);
                    }
                }
                map
            })
        } else {
            HashMap::new()
        };

        let mut addrs_dirty = false;
        let mut online_count = 0usize;
        for (idx, p, candidates) in collected {
            let reach = reachable_map.get(&p.id).copied();
            if let Some(sock) = reach {
                online_count += 1;
                let entry = addrs.entry(p.id).or_default();
                push_unique_addr(entry, sock, true);
                addrs_dirty = true;
            }
            results.push((idx, p, reach, candidates));
        }
        if addrs_dirty {
            save_peer_addrs(&data_dir, &addrs);
        }

        let use_color = use_ansi_color();
        let (c_reset, c_bold, c_dim, c_green, c_cyan, c_yellow) = if use_color {
            ("\x1b[0m", "\x1b[1m", "\x1b[2m", "\x1b[32m", "\x1b[36m", "\x1b[33m")
        } else {
            ("", "", "", "", "", "")
        };

        let name_width = results
            .iter()
            .map(|(_, p, _, _)| {
                let star = if default_id == Some(p.id) { 2 } else { 0 };
                p.name.chars().count() + star
            })
            .max()
            .unwrap_or(11)
            .max(11);
        let os_width = results
            .iter()
            .map(|(_, p, _, _)| p.platform.to_string().chars().count())
            .max()
            .unwrap_or(4)
            .max(4);

        println!(
            "{c_bold}Dispositivos emparejados{c_reset} {c_dim}({online_count} en línea / {} total){c_reset}",
            peers.len()
        );
        let header_line = format!(
            "{:<3} {:<14} {:<name_w$}  {:<os_w$}  {}",
            "#",
            "ESTADO",
            "DISPOSITIVO",
            "SO",
            "DIRECCIÓN",
            name_w = name_width,
            os_w = os_width,
        );
        println!("{c_dim}{header_line}{c_reset}");
        println!("{c_dim}{}{c_reset}", "─".repeat(header_line.chars().count().max(60)));

        for (idx, p, reach, candidates) in results {
            let is_default = default_id == Some(p.id);
            let display_name = if is_default {
                format!("{} ★", p.name)
            } else {
                p.name.clone()
            };
            let (status_raw, status_colored) = if reach.is_some() {
                ("● En línea", format!("{c_green}● En línea{c_reset}"))
            } else {
                ("○ Sin conexión", format!("{c_dim}○ Sin conexión{c_reset}"))
            };
            let status_pad = 14usize.saturating_sub(status_raw.chars().count());

            let addr_display = if let Some(sock) = reach {
                format!("{c_cyan}{sock}{c_reset}")
            } else if let Some(first) = candidates.first() {
                format!("{c_dim}{first} (última){c_reset}")
            } else {
                format!("{c_dim}sin IP{c_reset}")
            };

            let name_colored = if is_default {
                format!("{c_bold}{display_name}{c_reset}")
            } else {
                display_name.clone()
            };
            let name_pad = name_width.saturating_sub(display_name.chars().count());

            let os_str = p.platform.to_string();
            let os_pad = os_width.saturating_sub(os_str.chars().count());
            let os_colored = format!("{c_yellow}{os_str}{c_reset}");

            println!(
                "{:<3} {}{} {}{}  {}{}  {}",
                idx + 1,
                status_colored,
                " ".repeat(status_pad),
                name_colored,
                " ".repeat(name_pad),
                os_colored,
                " ".repeat(os_pad),
                addr_display,
            );
        }
        println!();
        println!("{c_dim}Tip: usa -d <#|nombre> para elegir destino (ej. sbridge-app --push -d 1 -t \"Hola\" -c \"Test\"){c_reset}");
        return 0;
    }

    if matches!(action, CliAction::Scan) {
        let rt = match tokio::runtime::Runtime::new() {
            Ok(rt) => rt,
            Err(e) => {
                eprintln!("Error inicializando runtime: {e}");
                return 1;
            }
        };
        let peers = rt.block_on(async {
            let local_id = identity.device.id;
            let mdns_fut = tokio::task::spawn_blocking(move || {
                discover_peers(Some(local_id), Duration::from_secs(3))
            });
            let ts_fut = network::discover_tailscale_peers(&identity);
            let (mdns_res, ts_peers) = tokio::join!(mdns_fut, ts_fut);
            let mut merged = mdns_res
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()))?;
            for tp in ts_peers {
                if !merged.iter().any(|p| p.id == tp.id) {
                    merged.push(tp);
                }
            }
            Ok::<_, String>(merged)
        });
        let peers = match peers {
            Ok(p) => p,
            Err(e) => {
                eprintln!("Error buscando dispositivos: {e}");
                return 1;
            }
        };
        if peers.is_empty() {
            println!("No se encontraron dispositivos SBridge en la red LAN ni en Tailscale.");
            return 0;
        }
        let mut addrs = load_peer_addrs(&data_dir);
        for (idx, p) in peers.iter().enumerate() {
            let entry = addrs.entry(p.id).or_default();
            for ip in &p.addrs {
                push_unique_addr(entry, SocketAddr::new(*ip, p.port), false);
            }
            let addr_str = p
                .addrs
                .first()
                .map(|ip| SocketAddr::new(*ip, p.port).to_string())
                .unwrap_or_else(|| "sin IP".to_string());
            println!("[{}] {} [{}] • {} ({})", idx + 1, p.name, p.platform, addr_str, p.id);
        }
        save_peer_addrs(&data_dir, &addrs);
        return 0;
    }

    let rt = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("Error inicializando runtime: {e}");
            return 1;
        }
    };

    let res: Result<(), String> = rt.block_on(async {
        match action {
            CliAction::Pair { target } => {
                let sock: SocketAddr = if let Ok(s) = network::resolve_target_addr(&target).await {
                    s
                } else {
                    let mut peers = discover_peers(Some(identity.device.id), Duration::from_secs(3))
                        .map_err(|e| e.to_string())?;
                    for tp in network::discover_tailscale_peers(&identity).await {
                        if !peers.iter().any(|p| p.id == tp.id) {
                            peers.push(tp);
                        }
                    }
                    let lower = target.to_lowercase();
                    let found = peers
                        .into_iter()
                        .find(|p| {
                            p.name.to_lowercase() == lower || p.name.to_lowercase().contains(&lower)
                        })
                        .ok_or_else(|| {
                            format!("No se encontró '{target}' en la red LAN ni en Tailscale. Usa --scan para ver los disponibles.")
                        })?;
                    let ip = found
                        .addrs
                        .first()
                        .copied()
                        .ok_or_else(|| "El dispositivo no anunció una IP".to_string())?;
                    SocketAddr::new(ip, found.port)
                };
                println!("Solicitando emparejamiento a {sock}... (acepta en el teléfono)");
                let peer = pair_with_peer(sock, &identity, &mut store)
                    .await
                    .map_err(|e| e.to_string())?;
                record_peer_addr(&data_dir, peer.id, sock);
                println!("Emparejado permanentemente con {} ({sock}).", peer.name);
                Ok(())
            }
            CliAction::SetDefault { target } => {
                let norm = target.trim().to_ascii_lowercase();
                if matches!(norm.as_str(), "none" | "off" | "clear" | "ninguno") {
                    save_default_peer_id(&data_dir, None)?;
                    println!("Dispositivo principal eliminado.");
                    return Ok(());
                }
                let peer = resolve_device(store.list(), Some(&target), None)?.clone();
                save_default_peer_id(&data_dir, Some(peer.id))?;
                println!("Dispositivo principal: {} ({}).", peer.name, peer.platform);
                Ok(())
            }
            CliAction::Push {
                title,
                body,
                device,
                priority,
            } => {
                let default_id = load_default_peer_id(&data_dir);
                let peer = resolve_device(store.list(), device.as_deref(), default_id)?.clone();
                let final_title = title
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| format!("SBridge • {}", identity.device.name));

                if let Ok(sock) = resolve_peer_addr(&data_dir, &identity, &peer).await {
                    if matches!(
                        tokio::time::timeout(
                            Duration::from_millis(1500),
                            send_notification_with_priority(
                                sock,
                                &identity,
                                &final_title,
                                &body,
                                priority,
                            ),
                        )
                        .await,
                        Ok(Ok(_))
                    ) {
                        println!("Notificación enviada a {} ({sock}).", peer.name);
                        return Ok(());
                    }
                }
                if let Ok(fresh_sock) = discover_peer_addr(&data_dir, &identity, peer.id).await {
                    if matches!(
                        tokio::time::timeout(
                            Duration::from_millis(1500),
                            send_notification_with_priority(
                                fresh_sock,
                                &identity,
                                &final_title,
                                &body,
                                priority,
                            ),
                        )
                        .await,
                        Ok(Ok(_))
                    ) {
                        println!("Notificación enviada a {} ({fresh_sock}).", peer.name);
                        return Ok(());
                    }
                }
                if peer.platform == sbridge_core::DevicePlatform::Android {
                    match send_push_via_fcm_relay(
                        &data_dir,
                        &identity,
                        &peer,
                        &final_title,
                        &body,
                        priority,
                    )
                    .await
                    {
                        Ok(()) => {
                            println!("Notificación enviada a {} vía FCM (TokiServer).", peer.name);
                            return Ok(());
                        }
                        Err(err) => {
                            return Err(format!(
                                "No se pudo entregar P2P ni vía FCM a {}: {err}",
                                peer.name
                            ));
                        }
                    }
                }
                Err(format!(
                    "Dispositivo {} no encontrado en LAN ni por VPN/Tailscale.",
                    peer.name
                ))
            }
            CliAction::Clipboard { text, device } => {
                let default_id = load_default_peer_id(&data_dir);
                let peer = resolve_device(store.list(), device.as_deref(), default_id)?.clone();
                let content = match text {
                    Some(t) if !t.is_empty() => clipboard::ClipboardContent::Text(t),
                    _ => clipboard::get_clipboard_content()?
                        .ok_or_else(|| "El portapapeles está vacío.".to_string())?,
                };
                let send_payload = |sock: SocketAddr| {
                    let identity_ref = &identity;
                    let content_ref = &content;
                    async move {
                        match content_ref {
                            clipboard::ClipboardContent::Text(t) => {
                                push_clipboard(sock, identity_ref, t).await.map(|_| ())
                            }
                            clipboard::ClipboardContent::Image { mime, bytes } => {
                                let b64 = encode_base64(bytes);
                                push_clipboard_image(sock, identity_ref, mime, &b64)
                                    .await
                                    .map(|_| ())
                            }
                        }
                    }
                };
                let sock = resolve_peer_addr(&data_dir, &identity, &peer).await?;
                if send_payload(sock).await.is_ok() {
                    println!("Portapapeles enviado a {} ({sock}).", peer.name);
                    return Ok(());
                }
                let fresh_sock = discover_peer_addr(&data_dir, &identity, peer.id).await?;
                send_payload(fresh_sock).await.map_err(|e| e.to_string())?;
                println!("Portapapeles enviado a {} ({fresh_sock}).", peer.name);
                Ok(())
            }
            CliAction::Sync { device } => {
                let default_id = load_default_peer_id(&data_dir);
                let peer = resolve_device(store.list(), device.as_deref(), default_id)?.clone();
                let payload = serde_json::json!({
                    "cmd": "sync",
                    "peer_id": peer.id.to_string(),
                });
                let msg = send_ipc_command(&data_dir, &payload.to_string()).await?;
                println!("{msg}");
                Ok(())
            }
            CliAction::Unsync => {
                let payload = serde_json::json!({ "cmd": "unsync" });
                let msg = send_ipc_command(&data_dir, &payload.to_string()).await?;
                println!("{msg}");
                Ok(())
            }
            CliAction::Send { files, device } => {
                let default_id = load_default_peer_id(&data_dir);
                let peer = resolve_device(store.list(), device.as_deref(), default_id)?.clone();
                let prepared = collect_files(&files).map_err(|e| e.to_string())?;
                if let Ok(sock) = resolve_peer_addr(&data_dir, &identity, &peer).await {
                    if send_files(sock, &identity, &mut store, &prepared, |_| {})
                        .await
                        .is_ok()
                    {
                        println!("{} archivo(s) enviado(s) a {} ({sock}).", prepared.len(), peer.name);
                        return Ok(());
                    }
                }
                if let Ok(fresh_sock) = discover_peer_addr(&data_dir, &identity, peer.id).await {
                    if send_files(fresh_sock, &identity, &mut store, &prepared, |_| {})
                        .await
                        .is_ok()
                    {
                        println!("{} archivo(s) enviado(s) a {} ({fresh_sock}).", prepared.len(), peer.name);
                        return Ok(());
                    }
                }
                if peer.platform == sbridge_core::DevicePlatform::Android {
                    let count = send_files_via_fcm_relay(
                        &data_dir,
                        &identity,
                        &peer,
                        &prepared,
                    )
                    .await
                    .map_err(|e| {
                        format!(
                            "No se pudo enviar P2P ni vía relay FCM a {}: {e}",
                            peer.name
                        )
                    })?;
                    println!(
                        "{count} archivo(s) enviado(s) a {} vía relay FCM E2E (TokiServer).",
                        peer.name
                    );
                    return Ok(());
                }
                Err(format!(
                    "Dispositivo {} no encontrado en LAN ni por VPN/Tailscale.",
                    peer.name
                ))
            }
            CliAction::Help | CliAction::List | CliAction::Scan => Ok(()),
        }
    });

    match res {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Error: {e}");
            1
        }
    }
}

async fn send_ipc_command(data_dir: &Path, json_line: &str) -> Result<String, String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let port_path = data_dir.join("ipc_port");
    let raw_port = std::fs::read_to_string(&port_path).map_err(|_| {
        "No se encontró una instancia activa de SBridge. Asegúrate de que sbridge.service esté corriendo.".to_string()
    })?;
    let port: u16 = raw_port
        .trim()
        .parse()
        .map_err(|_| "Puerto IPC inválido en ipc_port.".to_string())?;
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(|_| {
            "No se pudo conectar con la instancia activa de SBridge. Asegúrate de que sbridge.service esté corriendo.".to_string()
        })?;
    stream
        .write_all(format!("{json_line}\n").as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .await
        .map_err(|e| e.to_string())?;
    let resp: serde_json::Value =
        serde_json::from_str(line.trim()).map_err(|e| format!("Respuesta IPC inválida: {e}"))?;
    let ok = resp.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
    let msg = resp
        .get("msg")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if ok {
        Ok(msg)
    } else {
        Err(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multi_and_legacy_peer_addrs_formats() {
        let id = Uuid::parse_str("9388ad56-6214-42dd-b099-9003fe007e37").unwrap();
        let multi = r#"{
          "9388ad56-6214-42dd-b099-9003fe007e37": [
            "[2806:2f0:9780:c6dd::1]:53318",
            "192.168.1.22:53318",
            "100.64.0.10:53318"
          ]
        }"#;
        let parsed = parse_peer_addrs_json(multi);
        let list = parsed.get(&id).unwrap();
        assert_eq!(list.len(), 3);
        assert!(list[0].is_ipv4());
        assert_eq!(list[0], "192.168.1.22:53318".parse().unwrap());

        let legacy = r#"{"9388ad56-6214-42dd-b099-9003fe007e37": "192.168.1.22:53318"}"#;
        let parsed_legacy = parse_peer_addrs_json(legacy);
        assert_eq!(
            parsed_legacy.get(&id).unwrap(),
            &vec!["192.168.1.22:53318".parse::<SocketAddr>().unwrap()]
        );
    }

    #[test]
    fn parses_push_command() {
        let args = vec![
            "--push".into(),
            "-t".into(),
            "Titulo".into(),
            "-c".into(),
            "contenido".into(),
            "-d".into(),
            "1".into(),
        ];
        assert_eq!(
            parse_args(&args).unwrap(),
            CliAction::Push {
                title: Some("Titulo".into()),
                body: "contenido".into(),
                device: Some("1".into()),
                priority: NotificationPriority::Normal,
            }
        );
    }
}
