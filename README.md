# SBridge

Puente multiplataforma para transferencia directa de archivos, portapapeles, notificaciones push y control remoto entre **Linux**, **Windows** y **Android**, tanto en red local (**LAN / mDNS**) como por **VPN / Tailscale**, con fallback **FCM cifrado E2E** para dispositivos Android sin conexión directa.

## Funcionalidades actuales

* **Transferencia P2P de archivos** (LAN y Tailscale, puerto `53318`) con emparejamiento mutuo **Ed25519** e integridad **BLAKE3**.
* **Envío de archivos y notificaciones offline a Android vía FCM** con cifrado extremo a extremo (**X25519 + AES-256-GCM**). El relay nunca ve nombres ni contenido, y el archivo se elimina del servidor automáticamente tras guardarse en Descargas (TTL de respaldo: 24 h).
* **Portapapeles compartido**: envío manual (texto e imágenes), historial persistente y sincronización continua bidireccional (`--sync` / `--unsync`).
* **Notificaciones push** entre dispositivos con prioridades (`low`, `normal`, `high`, `urgent` y `--silent`).
* **Control remoto**: multimedia (play/pause, siguiente, anterior, stop, seek y estado en tiempo real), puntero/ratón remoto y apertura remota de enlaces (`open_url`).
* **Integración Android**:
  * Servicio en segundo plano con `MulticastLock` y receptor FCM *data-only* (funciona incluso sin notificación persistente activa).
  * `Share Intent` para recibir archivos/texto compartidos desde otras apps.
  * Exportación automática a `Descargas/SBridge/<MES AA>`.
* **CLI integrado** dentro de `sbridge-app` (sin argumentos inicia la interfaz gráfica).

## Estructura del proyecto

```text
SBridge/
├── crates/
│   └── sbridge-core/         # Núcleo Rust compartido (protocolo, identidad Ed25519,
│                             # store, descubrimiento mDNS, transferencia P2P)
├── apps/
│   └── sbridge-app/          # App Tauri v2 (Linux, Windows y Android)
│       ├── src/              # Frontend Web (TypeScript / Vite)
│       └── src-tauri/
│           ├── src/
│           │   ├── lib.rs              # AppState, comandos Tauri y setup principal
│           │   ├── cli.rs              # CLI integrado en sbridge-app
│           │   ├── lan_listener.rs     # Receptor P2P LAN/Tailscale
│           │   ├── media_poller.rs     # Polling multimedia remoto en Android
│           │   ├── ipc.rs              # Servidor IPC local (CLI → GUI)
│           │   ├── relay.rs            # Relay FCM (push y archivos E2E, URL base)
│           │   ├── peer_cache.rs       # Caché compartida de direcciones de peers
│           │   ├── android_bridge.rs   # Puente JNI centralizado para Android
│           │   ├── clipboard.rs        # Lectura/escritura y sync de portapapeles
│           │   ├── clipboard_history.rs# Persistencia del historial de portapapeles
│           │   ├── downloads.rs        # Carpetas mensuales y listado de recibidos
│           │   ├── media.rs            # Control multimedia multiplataforma
│           │   ├── pointer.rs          # Puntero/ratón remoto
│           │   ├── network.rs          # Resolución de hosts/IPs
│           │   ├── autostart.rs        # Inicio automático (Linux / Windows)
│           │   └── main.rs             # Punto de entrada
│           └── gen/android/app/src/main/java/com/sbridge/app/
│               ├── MainActivity.kt               # Activity principal, MediaStore, portapapeles, canales
│               ├── SBridgeMessagingService.kt    # FCM (push + descarga/descifrado E2E de archivos)
│               ├── SBridgeBackgroundService.kt   # ForegroundService y MulticastLock en LAN
│               ├── SBridgeMediaController.kt     # Control/notificación multimedia remota
│               └── SBridgeNotificationListener.kt# Acceso a sesiones multimedia del sistema
```

## Uso rápido del CLI (`sbridge-app`)

```bash
# Listar dispositivos emparejados y su estado
sbridge-app --list

# Buscar dispositivos en LAN y Tailscale
sbridge-app --scan

# Emparejar con un dispositivo cercano
sbridge-app --pair 192.168.1.10:53318

# Definir dispositivo principal por defecto
sbridge-app --default 1

# Enviar notificación push (con fallback FCM automático para Android)
sbridge-app --push -t "Build" -c "APK listo" -p high

# Enviar uno o más archivos (P2P o relay FCM E2E si Android está offline)
sbridge-app --send foto.png -d 1

# Portapapeles y sincronización continua
sbridge-app --clipboard -c "Hola mundo"
sbridge-app --sync
sbridge-app --unsync
```

## Compilación y pruebas

```bash
# Verificar workspace y ejecutar pruebas
cargo test

# Compilar app de escritorio (release, embebiendo el frontend)
cd apps/sbridge-app && npx tauri build --no-bundle

# Verificar librería Android (aarch64) sin empaquetar APK
export NDK_BIN="$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CC_aarch64_linux_android="$NDK_BIN/aarch64-linux-android24-clang"
export AR_aarch64_linux_android="$NDK_BIN/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$NDK_BIN/aarch64-linux-android24-clang"
cargo check --manifest-path apps/sbridge-app/src-tauri/Cargo.toml --target aarch64-linux-android --release --lib

# Compilar APK release (aarch64) o separado por arquitectura
export NDK_HOME="/ruta/al/android-ndk"
export JAVA_HOME="/ruta/al/jdk"
cd apps/sbridge-app && npx tauri android build --apk --target aarch64
# O generar un APK por cada ABI (arm64-v8a, armeabi-v7a, x86_64, x86) + universal:
cd apps/sbridge-app && npx tauri android build --apk --split-per-abi
```
