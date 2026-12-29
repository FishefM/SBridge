# Política de Privacidad de SBridge

**Última actualización:** 27 de diciembre de 2026

SBridge es una aplicación de código abierto diseñada para conectar tus propios dispositivos directamente en red local (LAN) o VPN privada (como Tailscale) con un enfoque **P2P y privacidad primero**.

## 1. Datos que se procesan localmente
Toda tu identidad criptográfica (**Ed25519**), la lista de dispositivos emparejados, el historial del portapapeles y los archivos recibidos se almacenan **únicamente en tus dispositivos**. SBridge no crea cuentas de usuario ni sube tus archivos o historial a la nube.

## 2. Transferencias directas (P2P)
Cuando dos dispositivos están en la misma LAN o VPN, los archivos, el portapapeles, el control multimedia, el puntero y las notificaciones viajan **directamente entre ambos dispositivos**, sin pasar por ningún servidor intermediario.

## 3. Notificaciones push en segundo plano (FCM + Relay opcional)
Para entregar notificaciones push cuando la aplicación Android está en segundo plano o fuera de la red local, SBridge utiliza **Firebase Cloud Messaging (FCM)** a través de un servidor relay (el oficial por defecto o uno propio configurado por el usuario en la app):

- **Qué datos recibe el relay:**
  - `deviceId` (UUID aleatorio generado localmente).
  - `fcmToken` (token técnico de Google Play Services para entregar el aviso al dispositivo).
  - `publicKeyHex` (clave pública Ed25519 para autenticar el dispositivo mediante firmas digitales y evitar suplantaciones).
  - `allowedSenders` (claves públicas de los dispositivos que tú decidiste emparejar).
  - Un nombre/etiqueta de dispositivo y la plataforma (`android`).
- **Cifrado extremo a extremo (E2E):**
  - El título y el cuerpo de cada notificación enviada por FCM se cifran en el dispositivo emisor con **AES-256-GCM** usando una clave simétrica única por par derivada mediante **Ed25519 → X25519 Diffie-Hellman + BLAKE3**.
  - **Ni el servidor relay ni Google/Firebase pueden leer el contenido de tus notificaciones.** Solo ven un bloque opaco (`nonce` y `ciphertext`).
- **Retención:** el relay no almacena el contenido de las notificaciones. Solo conserva el registro de tokens FCM mientras el dispositivo esté activo; los tokens inválidos se eliminan automáticamente cuando FCM responde `UNREGISTERED` o `NOT_FOUND`.

## 4. Servicios de terceros
- **Google Firebase Cloud Messaging (FCM):** utilizado exclusivamente para entregar notificaciones push en Android cuando la entrega P2P directa no está disponible.

## 5. Control del usuario
- Puedes cambiar el servidor relay desde el icono de información (**`i`**) dentro de la aplicación, o alojar tu propio relay.
- Puedes desvincular cualquier dispositivo en cualquier momento desde la app para revocar su acceso en `allowedSenders`.
- Puedes compilar SBridge desde el código fuente sin Firebase (`google-services.json` es opcional) para operar únicamente en modo P2P.

## 6. Contacto
Para dudas, reportes de seguridad o solicitudes relacionadas con privacidad, abre un *issue* en el repositorio oficial:
`https://github.com/FishefM/SBridge`
