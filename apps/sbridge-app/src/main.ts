import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import "./style.css";

interface DeviceInfo {
  id: string;
  name: string;
  platform: string;
  fingerprint: string;
  port: number;
  version: string;
  lanIp?: string | null;
  tailscaleIp?: string | null;
}

interface UpdateInfo {
  currentVersion: string;
  latestVersion: string;
  updateAvailable: boolean;
  fileName: string | null;
  downloadUrl: string | null;
}

interface UpdateProgressEvent {
  downloadedBytes: number;
  totalBytes: number;
}

interface InstallResult {
  savedPath: string;
  installerLaunched: boolean;
}

interface ReceivedFileDto {
  name: string;
  path: string;
  size: number;
  modifiedMs: number;
}

interface TransferReceivedEvent {
  peerName: string;
  fileCount: number;
}

interface ClipboardSyncStatusEvent {
  active: boolean;
  peerId: string | null;
  peerName: string | null;
}

interface ClipboardReceivedEvent {
  peerName: string;
  text: string;
}

interface ClipboardHistoryEntryDto {
  id: string;
  peerName: string;
  text: string;
  receivedMs: number;
}

interface NotificationReceivedEvent {
  peerName: string;
  title: string;
  body: string;
}

type MediaAction =
  | "play_pause"
  | "next"
  | "previous"
  | "stop"
  | "volume_up"
  | "volume_down"
  | "mute"
  | { seek: { position_ms: number } };

type MediaButtonAction =
  | "play_pause"
  | "next"
  | "previous"
  | "stop"
  | "volume_up"
  | "volume_down"
  | "mute";

interface MediaControlReceivedEvent {
  peerName: string;
  action: MediaAction;
}

interface MediaStatusDto {
  active: boolean;
  isPlaying: boolean;
  title: string;
  artist: string;
  player: string;
  artworkBase64?: string | null;
  positionMs?: number | null;
  durationMs?: number | null;
}

interface UnpairResultDto {
  removed: boolean;
  remoteConfirmed: boolean;
}

interface PeerUnpairedEvent {
  peerName: string;
}

type MouseButton = "left" | "right" | "middle";

type PointerAction =
  | { kind: "move"; dx: number; dy: number }
  | { kind: "click"; button: MouseButton }
  | { kind: "button_down"; button: MouseButton }
  | { kind: "button_up"; button: MouseButton }
  | { kind: "scroll"; dx: number; dy: number };

interface PeerDto {
  id: string;
  name: string;
  platform: string;
  addrs: string[];
  port: number;
}

interface TrustedPeerDto {
  id: string;
  name: string;
  platform: string;
}

interface ProgressEvent {
  fileName: string;
  totalTransferred: number;
  totalBytes: number;
}

interface IncomingOfferEvent {
  offerId: string;
  peerName: string;
  peerPlatform: string;
  peerFingerprint: string;
  fileCount: number;
  totalBytes: number;
  isPairOnly: boolean;
}

const deviceInfoEl = document.getElementById("device-info")!;
const deviceInfoBtn = document.getElementById("device-info-btn") as HTMLButtonElement | null;
const deviceInfoModal = document.getElementById("device-info-modal");
const deviceInfoCloseBtn = document.getElementById("device-info-close-btn") as HTMLButtonElement | null;
const pushRelayModeBtn = document.getElementById("push-relay-mode-btn") as HTMLButtonElement | null;
const pushRelayCustomBox = document.getElementById("push-relay-custom-box");
const pushRelayInput = document.getElementById("push-relay-input") as HTMLInputElement | null;
const pushRelaySaveBtn = document.getElementById("push-relay-save-btn") as HTMLButtonElement | null;
const pushRelayStatusEl = document.getElementById("push-relay-status");
const fingerprintEl = document.getElementById("fingerprint-badge")!;
const peersListEl = document.getElementById("peers-list")!;
const trustedListEl = document.getElementById("trusted-list")!;
const transferCardEl = document.getElementById("transfer-card")!;
const progressBarEl = document.getElementById("progress-bar")!;
const statusTextEl = document.getElementById("status-text")!;
const scanBtn = document.getElementById("scan-btn") as HTMLButtonElement;
const refreshTrustedBtn = document.getElementById("refresh-trusted-btn") as HTMLButtonElement;
const checkUpdateBtn = document.getElementById("check-update-btn") as HTMLButtonElement;
const installUpdateBtn = document.getElementById("install-update-btn") as HTMLButtonElement;
const updateStatusEl = document.getElementById("update-status")!;
const updateProgressWrap = document.getElementById("update-progress-wrap")!;
const updateProgressBar = document.getElementById("update-progress-bar")!;
const receivedListEl = document.getElementById("received-list")!;
const receivedPaginationEl = document.getElementById("received-pagination")!;
const receivedPrevBtn = document.getElementById("received-prev") as HTMLButtonElement;
const receivedNextBtn = document.getElementById("received-next") as HTMLButtonElement;
const receivedPageButtonsEl = document.getElementById("received-page-buttons")!;
const filesE2eInfoBtn = document.getElementById("files-e2e-info-btn") as HTMLButtonElement | null;
const filesE2eInfoBox = document.getElementById("files-e2e-info-box");
const downloadDirLabelEl = document.getElementById("download-dir-label");
const downloadDirChangeBtn = document.getElementById("download-dir-change-btn") as HTMLButtonElement | null;
const downloadDirEditBox = document.getElementById("download-dir-edit-box");
const downloadDirInput = document.getElementById("download-dir-input") as HTMLInputElement | null;
const downloadDirSaveBtn = document.getElementById("download-dir-save-btn") as HTMLButtonElement | null;
const downloadDirResetBtn = document.getElementById("download-dir-reset-btn") as HTMLButtonElement | null;
const refreshReceivedBtn = document.getElementById("refresh-received-btn") as HTMLButtonElement;
const renameBtn = document.getElementById("rename-btn") as HTMLButtonElement;
const renameBox = document.getElementById("rename-box")!;
const renameInput = document.getElementById("rename-input") as HTMLInputElement;
const renameSaveBtn = document.getElementById("rename-save-btn") as HTMLButtonElement;
const renameCancelBtn = document.getElementById("rename-cancel-btn") as HTMLButtonElement;
const shareBannerEl = document.getElementById("share-banner")!;
const shareTitleEl = document.getElementById("share-title")!;
const shareFilesDescEl = document.getElementById("share-files-desc")!;
const shareCancelBtn = document.getElementById("share-cancel-btn") as HTMLButtonElement;
const clipboardStatusEl = document.getElementById("clipboard-sync-status")!;
const clipboardTargetLabelEl = document.getElementById("clipboard-target-label")!;
const clipboardDisconnectBtn = document.getElementById("clipboard-disconnect-btn") as HTMLButtonElement;
const clipboardSendBtn = document.getElementById("clipboard-send-btn") as HTMLButtonElement;
const clipboardSyncBtn = document.getElementById("clipboard-sync-btn") as HTMLButtonElement;
const notifTargetLabelEl = document.getElementById("notif-target-label")!;
const notifTitleInput = document.getElementById("notif-title-input") as HTMLInputElement;
const notifBodyInput = document.getElementById("notif-body-input") as HTMLTextAreaElement;
const notifPriorityTrigger = document.getElementById("notif-priority-trigger") as HTMLButtonElement | null;
const notifPriorityDotEl = document.getElementById("notif-priority-dot");
const notifPriorityLabelEl = document.getElementById("notif-priority-label");
const notifPrioritySheet = document.getElementById("notif-priority-sheet");
const notifPriorityCloseBtn = document.getElementById("notif-priority-close-btn") as HTMLButtonElement | null;
const notifPriorityListEl = document.getElementById("notif-priority-list");
const notifSettingsBtn = document.getElementById("notif-settings-btn") as HTMLButtonElement | null;
const notifStatusEl = document.getElementById("notif-status")!;
const notifSendBtn = document.getElementById("notif-send-btn") as HTMLButtonElement;
const batteryOptBtn = document.getElementById("battery-opt-btn") as HTMLButtonElement;
const notifAccessBtn = document.getElementById("notif-access-btn") as HTMLButtonElement;
const autostartBtn = document.getElementById("autostart-btn") as HTMLButtonElement;
const updatesCardEl = document.getElementById("updates-card")!;
const manualAddrInput = document.getElementById("manual-addr-input") as HTMLInputElement;
const manualPairBtn = document.getElementById("manual-pair-btn") as HTMLButtonElement;
const carouselCounterEl = document.getElementById("carousel-counter")!;
const deviceControlPanel = document.getElementById("device-control-panel")!;
const selectedDeviceDotEl = document.getElementById("selected-device-dot")!;
const selectedDeviceNameEl = document.getElementById("selected-device-name")!;
const selectedDevicePlatformEl = document.getElementById("selected-device-platform")!;
const selectedDeviceDefaultBadge = document.getElementById("selected-device-default-badge")!;
const selectedDeviceSyncBadge = document.getElementById("selected-device-sync-badge")!;
const ctrlDefaultBtn = document.getElementById("ctrl-default-btn") as HTMLButtonElement;
const ctrlSendFilesBtn = document.getElementById("ctrl-send-files-btn") as HTMLButtonElement;
const ctrlUnpairBtn = document.getElementById("ctrl-unpair-btn") as HTMLButtonElement;
const ctrlStatusEl = document.getElementById("ctrl-status")!;
const mediaTargetLabelEl = document.getElementById("media-target-label")!;
const mediaStatusEl = document.getElementById("media-status")!;
const mediaRefreshBtn = document.getElementById("media-refresh-btn") as HTMLButtonElement;
const mediaNpDotEl = document.getElementById("media-np-dot")!;
const mediaNpCoverEl = document.getElementById("media-np-cover") as HTMLImageElement;
const mediaNpTitleEl = document.getElementById("media-np-title")!;
const mediaNpMetaEl = document.getElementById("media-np-meta")!;
const mediaTimelineEl = document.getElementById("media-timeline")!;
const mediaPosLabelEl = document.getElementById("media-pos-label")!;
const mediaSeekSliderEl = document.getElementById("media-seek-slider") as HTMLInputElement;
const mediaDurLabelEl = document.getElementById("media-dur-label")!;
const mediaActionBtns = Array.from(
  document.querySelectorAll<HTMLButtonElement>("[data-media-action]")
);
const pointerCardEl = document.getElementById("pointer-card")!;
const pointerEmptyMobileEl = document.getElementById("pointer-empty-mobile");

function syncPointerEmptyState() {
  if (!pointerEmptyMobileEl) return;
  pointerEmptyMobileEl.classList.toggle("hidden", !pointerCardEl.classList.contains("hidden"));
}
const pointerSensitivityTrigger = document.getElementById("pointer-sensitivity-trigger") as HTMLButtonElement | null;
const pointerSensitivityLabelEl = document.getElementById("pointer-sensitivity-label");
const pointerSensitivitySheet = document.getElementById("pointer-sensitivity-sheet");
const pointerSensitivityCloseBtn = document.getElementById("pointer-sensitivity-close-btn") as HTMLButtonElement | null;
const pointerSensitivityListEl = document.getElementById("pointer-sensitivity-list");
const pointerTargetLabelEl = document.getElementById("pointer-target-label")!;
const pointerPadEl = document.getElementById("pointer-pad")!;
const pointerLeftBtn = document.getElementById("pointer-left-btn") as HTMLButtonElement;
const pointerRightBtn = document.getElementById("pointer-right-btn") as HTMLButtonElement;
const pointerScrollUpBtn = document.getElementById("pointer-scroll-up-btn") as HTMLButtonElement;
const pointerScrollDownBtn = document.getElementById("pointer-scroll-down-btn") as HTMLButtonElement;
const pointerStatusEl = document.getElementById("pointer-status")!;
const clipboardHistoryStatusEl = document.getElementById("clipboard-history-status")!;
const clipboardHistoryListEl = document.getElementById("clipboard-history-list")!;
const clipboardHistoryClearBtn = document.getElementById("clipboard-history-clear-btn") as HTMLButtonElement;
const clipboardHistoryPaginationEl = document.getElementById("clipboard-history-pagination")!;
const clipboardHistoryPrevBtn = document.getElementById("clipboard-history-prev") as HTMLButtonElement;
const clipboardHistoryNextBtn = document.getElementById("clipboard-history-next") as HTMLButtonElement;
const clipboardHistoryPageInfoEl = document.getElementById("clipboard-history-page-info")!;

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

const offerModal = document.getElementById("offer-modal")!;
const offerTitle = document.getElementById("offer-title")!;
const offerDesc = document.getElementById("offer-desc")!;
const offerAcceptBtn = document.getElementById("offer-accept")!;
const offerRejectBtn = document.getElementById("offer-reject")!;
const shareTargetModal = document.getElementById("share-target-modal")!;
const shareModalTitle = document.getElementById("share-modal-title")!;
const shareModalDesc = document.getElementById("share-modal-desc")!;
const shareModalDeviceListEl = document.getElementById("share-modal-device-list")!;
const shareModalCloseBtn = document.getElementById("share-modal-close-btn") as HTMLButtonElement | null;
let shareSelectedPeerId: string | null = null;
const shareModalCancelBtn = document.getElementById("share-modal-cancel") as HTMLButtonElement;
const shareModalConfirmBtn = document.getElementById("share-modal-confirm") as HTMLButtonElement;

let activeOfferId: string | null = null;
let pendingUnpairPeer: TrustedPeerDto | null = null;
let pendingUpdate: UpdateInfo | null = null;
let currentDeviceName = "";
let currentPlatform = "";
let autostartEnabled = false;
let pendingSharedFiles: string[] = [];
let pendingSharedTexts: string[] = [];
let trustedPeers: TrustedPeerDto[] = [];
let onlinePeerIds = new Set<string>();
let lastScannedPeers: PeerDto[] = [];
let transferHideTimer: number | null = null;
let selectedPeerId: string | null = null;
let defaultPeerId: string | null = null;

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function osBadgeClass(platform: string): string {
  const p = platform.toLowerCase();
  if (p === "linux") return "os-linux";
  if (p === "windows") return "os-windows";
  if (p === "android") return "os-android";
  return "";
}

function osIconSvg(platform: string): string {
  const p = platform.toLowerCase();
  if (p === "android") {
    return `<svg class="os-badge-svg" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M17.6 9.48l1.84-3.18c.16-.31.04-.69-.26-.85a.637.637 0 0 0-.83.22l-1.88 3.24a11.43 11.43 0 0 0-8.94 0L5.65 5.67a.643.643 0 0 0-.87-.2c-.28.18-.37.54-.22.83L6.4 9.48A10.78 10.78 0 0 0 1 18h22a10.78 10.78 0 0 0-5.4-8.52zM7 15.25a1.25 1.25 0 1 1 0-2.5 1.25 1.25 0 0 1 0 2.5zm10 0a1.25 1.25 0 1 1 0-2.5 1.25 1.25 0 0 1 0 2.5z"/></svg>`;
  }
  if (p === "windows") {
    return `<svg class="os-badge-svg" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M3 5.5l7.5-1v7H3v-6zm0 13l7.5 1v-7H3v6zm8.5 1.15L21 21v-8.5h-9.5v7.15zm0-15.3V11.5H21V3l-9.5 1.35z"/></svg>`;
  }
  if (p === "linux") {
    return `<svg class="os-badge-svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="4 17 10 11 4 5"></polyline><line x1="12" y1="19" x2="20" y2="19"></line></svg>`;
  }
  return `<svg class="os-badge-svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="14" rx="2"></rect><line x1="8" y1="21" x2="16" y2="21"></line></svg>`;
}

function osBadgeHtml(platform: string, alignRight = false): string {
  const cls = osBadgeClass(platform);
  const label = escapeHtml(platform);
  const rightCls = alignRight ? " os-align-right" : "";
  return `<span class="pill-badge os-icon-badge ${cls}${rightCls}" title="${label}" aria-label="${label}">${osIconSvg(platform)}</span>`;
}

function isTailscaleIpStr(ip: string): boolean {
  const parts = ip.split(".");
  if (parts.length !== 4) return false;
  const o0 = Number(parts[0]);
  const o1 = Number(parts[1]);
  return o0 === 100 && o1 >= 64 && o1 <= 127;
}

function ipBadgeGroupHtml(ip: string, port?: number): string {
  const hostPort = port ? `${ip}:${port}` : ip;
  if (ip.includes(":")) {
    return `<span class="pill-badge net-ipv6">IPv6</span><span class="pill-badge net-meta">${escapeHtml(hostPort)}</span>`;
  }
  if (isTailscaleIpStr(ip)) {
    return `<span class="pill-badge net-tailscale">Tailscale</span><span class="pill-badge net-meta">${escapeHtml(hostPort)}</span>`;
  }
  return `<span class="pill-badge net-lan">LAN</span><span class="pill-badge net-meta">${escapeHtml(hostPort)}</span>`;
}

function targetLabelHtml(name: string, _platform: string): string {
  return `<strong>${escapeHtml(name)}</strong>`;
}

function showTransferCard() {
  if (transferHideTimer !== null) {
    window.clearTimeout(transferHideTimer);
    transferHideTimer = null;
  }
  transferCardEl.classList.remove("hidden");
}

function scheduleHideTransferCard(delayMs = 2500) {
  if (transferHideTimer !== null) {
    window.clearTimeout(transferHideTimer);
  }
  transferHideTimer = window.setTimeout(() => {
    transferCardEl.classList.add("hidden");
    transferHideTimer = null;
  }, delayMs);
}
let clipboardSyncStatus: ClipboardSyncStatusEvent = {
  active: false,
  peerId: null,
  peerName: null,
};
let desiredSyncPeerId: string | null = null;
let onlineRefreshInFlight = false;
let scanInFlight = false;
let reconnectInFlight = false;
let lastForegroundScanAt = 0;

function updateShareBanner() {
  if (pendingSharedFiles.length === 0) {
    shareBannerEl.classList.add("hidden");
    return;
  }
  const names = pendingSharedFiles.map((p) => p.split(/[/\\]/).pop() || p);
  shareTitleEl.textContent = `Compartir ${pendingSharedFiles.length} archivo(s)`;
  shareFilesDescEl.textContent = `${names.join(", ")} — Pulsa "Enviar" en el dispositivo destino.`;
  shareBannerEl.classList.remove("hidden");
}

function renderShareModalDeviceList() {
  shareModalDeviceListEl.innerHTML = "";
  for (const peer of trustedPeers) {
    const li = document.createElement("li");
    const btn = document.createElement("button");
    btn.type = "button";
    const isActive = peer.id === shareSelectedPeerId;
    btn.className = `device-picker-item${isActive ? " active" : ""}`;
    const online = onlinePeerIds.has(peer.id);
    const isDefault = defaultPeerId === peer.id;
    const defaultBadge = isDefault ? `<span class="pill-badge badge-default">Principal</span>` : "";
    const checkSvg = isActive
      ? `<svg class="icon-svg device-picker-check" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"></polyline></svg>`
      : "";
    btn.innerHTML = `<span class="status-dot ${online ? "online" : "offline"}" data-peer-dot="${escapeHtml(peer.id)}" title="${online ? "En línea" : "Sin respuesta"}"></span><span class="device-picker-item-name">${escapeHtml(peer.name)}</span>${defaultBadge}${osBadgeHtml(peer.platform, true)}${checkSvg}`;
    btn.onclick = () => {
      shareSelectedPeerId = peer.id;
      renderShareModalDeviceList();
    };
    li.appendChild(btn);
    shareModalDeviceListEl.appendChild(li);
  }
}

function openShareTargetModal() {
  if (trustedPeers.length === 0) return;
  if (pendingSharedFiles.length === 0 && pendingSharedTexts.length === 0) return;
  if (!shareTargetModal.classList.contains("hidden")) return;

  const preferredId =
    defaultPeerId && trustedPeers.some((p) => p.id === defaultPeerId)
      ? defaultPeerId
      : selectedPeerId && trustedPeers.some((p) => p.id === selectedPeerId)
        ? selectedPeerId
        : trustedPeers[0].id;
  shareSelectedPeerId = preferredId;
  renderShareModalDeviceList();

  if (pendingSharedFiles.length > 0) {
    const names = pendingSharedFiles.map((p) => p.split(/[/\\]/).pop() || p);
    shareModalTitle.textContent = `Enviar ${pendingSharedFiles.length} archivo(s)`;
    shareModalDesc.textContent = names.join(", ");
    shareModalConfirmBtn.textContent = "Confirmar y enviar";
  } else {
    const text = pendingSharedTexts.join("\n").trim();
    const urlMatch = text.match(/https?:\/\/[^\s]+/i);
    if (urlMatch) {
      shareModalTitle.textContent = "Abrir enlace en dispositivo";
      shareModalDesc.textContent = urlMatch[0];
      shareModalConfirmBtn.textContent = "Confirmar y abrir";
    } else {
      shareModalTitle.textContent = "Enviar texto compartido";
      shareModalDesc.textContent = text.length > 140 ? `${text.slice(0, 140)}...` : text;
      shareModalConfirmBtn.textContent = "Confirmar y enviar";
    }
  }

  shareTargetModal.classList.remove("hidden");
}

async function flushPendingSharedTextsForPeer(peer: TrustedPeerDto, explicitTexts?: string[]) {
  const source = explicitTexts ?? pendingSharedTexts;
  if (source.length === 0) return;
  const text = source.join("\n").trim();
  if (!explicitTexts) {
    pendingSharedTexts = [];
  }
  const urlMatch = text.match(/https?:\/\/[^\s]+/i);
  if (urlMatch) {
    const url = urlMatch[0];
    clipboardStatusEl.textContent = `Abriendo enlace en ${peer.name}...`;
    try {
      await invoke("open_url_on_peer", { peerId: peer.id, url });
      clipboardStatusEl.textContent = `Enlace abierto en ${peer.name}: ${url}`;
    } catch (err) {
      clipboardStatusEl.textContent = `Error al abrir enlace: ${String(err)}`;
    }
    return;
  }
  clipboardStatusEl.textContent = `Enviando texto compartido a ${peer.name}...`;
  try {
    await invoke("push_clipboard_to_peer", { peerId: peer.id, text });
    clipboardStatusEl.textContent = `Texto compartido enviado al portapapeles de ${peer.name}.`;
  } catch (err) {
    clipboardStatusEl.textContent = `Error al enviar texto compartido: ${String(err)}`;
  }
}

async function checkPendingSharedFiles() {
  let hasNew = false;
  try {
    const incoming = await invoke<string[]>("take_pending_shared_files");
    if (incoming.length > 0) {
      pendingSharedFiles = [...pendingSharedFiles, ...incoming];
      updateShareBanner();
      hasNew = true;
    }
  } catch {
    // ignore on non-Android
  }
  try {
    const incomingTexts = await invoke<string[]>("take_pending_shared_texts");
    if (incomingTexts.length > 0) {
      pendingSharedTexts = [...pendingSharedTexts, ...incomingTexts];
      hasNew = true;
    }
  } catch {
    // ignore on non-Android
  }
  if (hasNew) {
    openShareTargetModal();
  }
}

const cancelShareModal = () => {
  pendingSharedFiles = [];
  pendingSharedTexts = [];
  updateShareBanner();
  shareTargetModal.classList.add("hidden");
};

shareModalCancelBtn.onclick = cancelShareModal;
shareModalCloseBtn?.addEventListener("click", cancelShareModal);
shareTargetModal.addEventListener("click", (e) => {
  if (e.target === shareTargetModal) cancelShareModal();
});

shareModalConfirmBtn.onclick = async () => {
  const chosen = trustedPeers.find((p) => p.id === shareSelectedPeerId) ?? getSelectedPeer();
  if (!chosen) return;
  const filesToSend = [...pendingSharedFiles];
  const textsToSend = [...pendingSharedTexts];
  pendingSharedFiles = [];
  pendingSharedTexts = [];
  updateShareBanner();
  shareTargetModal.classList.add("hidden");
  selectCarouselPeer(chosen.id, true);
  if (filesToSend.length > 0) {
    await sendFilesToTrustedPeer(chosen, ctrlSendFilesBtn, filesToSend);
  } else if (textsToSend.length > 0) {
    await flushPendingSharedTextsForPeer(chosen, textsToSend);
  }
};

shareCancelBtn.onclick = () => {
  pendingSharedFiles = [];
  updateShareBanner();
};

function renderDeviceInfoBadges(info: DeviceInfo) {
  const rows: string[] = [
    `<div class="info-device-header"><strong>${escapeHtml(info.name)}</strong>${osBadgeHtml(info.platform, true)}</div>`,
    `<div class="info-kv-row"><span class="info-kv-label">Versión</span><span class="info-kv-val">v${escapeHtml(info.version)}</span></div>`,
    `<div class="info-kv-row"><span class="info-kv-label">Puerto</span><span class="info-kv-val">${info.port}</span></div>`,
  ];
  if (info.lanIp) {
    rows.push(`<div class="info-kv-row"><span class="info-kv-label"><span class="pill-badge net-lan">LAN</span>IP</span><span class="info-kv-val">${escapeHtml(info.lanIp)}</span></div>`);
  }
  if (info.tailscaleIp) {
    rows.push(`<div class="info-kv-row"><span class="info-kv-label"><span class="pill-badge net-tailscale">Tailscale</span>IP</span><span class="info-kv-val">${escapeHtml(info.tailscaleIp)}</span></div>`);
  }
  rows.push(`<div class="info-kv-row"><span class="info-kv-label">Huella</span><span class="info-kv-val">${escapeHtml(info.fingerprint)}</span></div>`);
  deviceInfoEl.innerHTML = rows.join("");
}

function applyPushRelayUi(customUrl: string) {
  const isCustom = Boolean(customUrl.trim());
  pushRelayCustomBox?.classList.toggle("hidden", !isCustom);
  if (pushRelayInput) pushRelayInput.value = customUrl;
  if (pushRelayModeBtn) {
    pushRelayModeBtn.textContent = isCustom ? "Usar oficial" : "Usar propio";
  }
  if (pushRelayStatusEl) {
    pushRelayStatusEl.textContent = isCustom
      ? "Usando servidor personalizado."
      : "Usando servidor oficial (por defecto).";
  }
}

if (deviceInfoBtn && deviceInfoModal) {
  deviceInfoBtn.onclick = async () => {
    deviceInfoModal.classList.remove("hidden");
    try {
      const current = await invoke<string>("get_push_relay_url");
      applyPushRelayUi(current);
    } catch {
      applyPushRelayUi("");
    }
  };
  deviceInfoCloseBtn?.addEventListener("click", () => deviceInfoModal.classList.add("hidden"));
  deviceInfoModal.addEventListener("click", (e) => {
    if (e.target === deviceInfoModal) {
      deviceInfoModal.classList.add("hidden");
    }
  });
}

if (pushRelayModeBtn) {
  pushRelayModeBtn.onclick = async () => {
    const showingCustom = pushRelayCustomBox && !pushRelayCustomBox.classList.contains("hidden");
    if (showingCustom) {
      try {
        await invoke<string>("set_push_relay_url", { url: "" });
        applyPushRelayUi("");
      } catch (err) {
        if (pushRelayStatusEl) pushRelayStatusEl.textContent = `Error: ${String(err)}`;
      }
    } else {
      pushRelayCustomBox?.classList.remove("hidden");
      pushRelayModeBtn.textContent = "Usar oficial";
      if (pushRelayStatusEl) pushRelayStatusEl.textContent = "Ingresa la URL de tu servidor relay.";
      pushRelayInput?.focus();
    }
  };
}

if (pushRelaySaveBtn && pushRelayInput) {
  pushRelaySaveBtn.onclick = async () => {
    pushRelaySaveBtn.disabled = true;
    try {
      const saved = await invoke<string>("set_push_relay_url", { url: pushRelayInput.value });
      if (pushRelayInput.value.trim()) {
        applyPushRelayUi(saved);
      } else {
        applyPushRelayUi("");
      }
    } catch (err) {
      if (pushRelayStatusEl) {
        pushRelayStatusEl.textContent = `Error: ${String(err)}`;
      }
    } finally {
      pushRelaySaveBtn.disabled = false;
    }
  };
}

async function loadDeviceInfo() {
  const info = await invoke<DeviceInfo>("get_device_info");
  currentDeviceName = info.name;
  currentPlatform = info.platform;
  renderDeviceInfoBadges(info);
  fingerprintEl.textContent = info.fingerprint;
  if (info.platform !== "android") {
    updatesCardEl.classList.add("hidden");
    pointerCardEl.classList.add("hidden");
    void refreshAutostartButton();
  } else {
    autostartBtn.classList.add("hidden");
    pointerCardEl.classList.remove("hidden");
  }
  syncPointerEmptyState();
}

renameBtn.onclick = () => {
  renameInput.value = currentDeviceName;
  renameBox.classList.remove("hidden");
  renameInput.focus();
};

renameCancelBtn.onclick = () => {
  renameBox.classList.add("hidden");
};

renameSaveBtn.onclick = async () => {
  const nextName = renameInput.value.trim();
  if (!nextName) return;
  renameSaveBtn.disabled = true;
  try {
    const info = await invoke<DeviceInfo>("rename_device", { name: nextName });
    currentDeviceName = info.name;
    renderDeviceInfoBadges(info);
    renameBox.classList.add("hidden");
  } catch (err) {
    statusTextEl.textContent = `Error al renombrar: ${String(err)}`;
  } finally {
    renameSaveBtn.disabled = false;
  }
};

function getSelectedPeer(): TrustedPeerDto | null {
  if (!selectedPeerId) return null;
  return trustedPeers.find((p) => p.id === selectedPeerId) ?? null;
}

function isDesktopPlatform(platform: string): boolean {
  const p = platform.toLowerCase();
  return p === "linux" || p === "windows";
}

function getSelectedDesktopPeer(): TrustedPeerDto | null {
  const peer = getSelectedPeer();
  if (!peer || !isDesktopPlatform(peer.platform)) return null;
  return peer;
}

function isBothAndroid(peer: TrustedPeerDto | null): boolean {
  return currentPlatform === "android" && Boolean(peer && peer.platform.toLowerCase() === "android");
}

function updatePointerControlState() {
  const peer = getSelectedPeer();
  const desktopPeer = getSelectedDesktopPeer();
  const enabled = Boolean(desktopPeer);

  if (currentPlatform !== "android" || isBothAndroid(peer)) {
    pointerCardEl.classList.add("hidden");
  } else {
    pointerCardEl.classList.remove("hidden");
  }
  syncPointerEmptyState();

  if (!peer) {
    pointerTargetLabelEl.textContent = "Sin dispositivo seleccionado.";
  } else if (!desktopPeer) {
    pointerTargetLabelEl.innerHTML = `${osBadgeHtml(peer.platform)}<span><strong>${escapeHtml(peer.name)}</strong> no es una PC (solo Linux / Windows).</span>`;
  } else {
    pointerTargetLabelEl.innerHTML = targetLabelHtml(desktopPeer.name, desktopPeer.platform);
  }

  pointerPadEl.classList.toggle("disabled", !enabled);
  pointerLeftBtn.disabled = !enabled;
  pointerRightBtn.disabled = !enabled;
  pointerScrollUpBtn.disabled = !enabled;
  pointerScrollDownBtn.disabled = !enabled;
}

function updateSelectedDeviceSyncState() {
  const peer = getSelectedPeer();
  if (!peer) {
    selectedDeviceSyncBadge.classList.add("hidden");
    return;
  }
  const isSyncedWithSelected = Boolean(clipboardSyncStatus.active && clipboardSyncStatus.peerId === peer.id);
  selectedDeviceSyncBadge.classList.toggle("hidden", !isSyncedWithSelected);
}

function updateSelectedDeviceDefaultState() {
  const peer = getSelectedPeer();
  const isDefault = Boolean(peer && defaultPeerId === peer.id);
  selectedDeviceDefaultBadge.classList.toggle("hidden", !isDefault);
  const defaultTitle = isDefault ? "Quitar principal" : "Fijar principal";
  ctrlDefaultBtn.title = defaultTitle;
  ctrlDefaultBtn.setAttribute("aria-label", defaultTitle);
  ctrlDefaultBtn.classList.toggle("btn-default-active", isDefault);
  ctrlDefaultBtn.disabled = !peer;
  renderDevicePickerSheet();
}

function selectCarouselPeer(peerId: string | null, _scrollIntoView = true) {
  selectedPeerId = peerId;
  const idx = trustedPeers.findIndex((p) => p.id === peerId);
  const peer = idx >= 0 ? trustedPeers[idx] : null;

  if (!peer) {
    carouselCounterEl.textContent = "0 / 0";
    deviceControlPanel.classList.add("hidden");
    clipboardTargetLabelEl.textContent = "Sin dispositivo seleccionado.";
    notifTargetLabelEl.textContent = "Sin dispositivo seleccionado.";
    mediaTargetLabelEl.textContent = "Sin dispositivo seleccionado.";
    clipboardSendBtn.disabled = true;
    clipboardSyncBtn.disabled = true;
    notifSendBtn.disabled = true;
    mediaActionBtns.forEach((btn) => {
      btn.disabled = true;
    });
    mediaRefreshBtn.disabled = true;
    applyMediaStatus(null);
    updatePointerControlState();
    updateSelectedDeviceSyncState();
    updateSelectedDeviceDefaultState();
    return;
  }

  carouselCounterEl.textContent = `${idx + 1} / ${trustedPeers.length}`;
  selectedDeviceNameEl.textContent = peer.name;
  selectedDevicePlatformEl.className = `pill-badge os-icon-badge os-align-right ${osBadgeClass(peer.platform)}`;
  selectedDevicePlatformEl.innerHTML = osIconSvg(peer.platform);
  selectedDevicePlatformEl.title = peer.platform;
  selectedDevicePlatformEl.setAttribute("aria-label", peer.platform);
  const isOnline = onlinePeerIds.has(peer.id);
  selectedDeviceDotEl.classList.toggle("online", isOnline);
  selectedDeviceDotEl.classList.toggle("offline", !isOnline);
  selectedDeviceDotEl.title = isOnline ? "En línea" : "Sin respuesta";
  deviceControlPanel.classList.remove("hidden");

  const targetHtml = targetLabelHtml(peer.name, peer.platform);
  clipboardTargetLabelEl.innerHTML = targetHtml;
  notifTargetLabelEl.innerHTML = targetHtml;
  mediaTargetLabelEl.innerHTML = targetHtml;
  clipboardSendBtn.disabled = false;
  const hideSync = isBothAndroid(peer) && !clipboardSyncStatus.active;
  clipboardSyncBtn.classList.toggle("hidden", hideSync);
  clipboardSyncBtn.disabled = clipboardSyncStatus.active || hideSync;
  notifSendBtn.disabled = false;
  mediaRefreshBtn.disabled = false;
  mediaActionBtns.forEach((btn) => {
    btn.disabled = false;
  });

  updatePointerControlState();
  updateSelectedDeviceSyncState();
  updateSelectedDeviceDefaultState();
  void refreshSelectedPeerMediaStatus();
  renderDevicePickerSheet();
}

const devicePickerEmptyEl = document.getElementById("device-picker-empty");
const devicePickerTrigger = document.getElementById("device-picker-trigger") as HTMLButtonElement | null;
const devicePickerSheet = document.getElementById("device-picker-sheet");
const devicePickerCloseBtn = document.getElementById("device-picker-close-btn") as HTMLButtonElement | null;
const devicePickerListEl = document.getElementById("device-picker-list");

function openDevicePickerSheet() {
  if (!devicePickerSheet || trustedPeers.length === 0) return;
  devicePickerSheet.classList.remove("hidden");
  devicePickerTrigger?.setAttribute("aria-expanded", "true");
}

function closeDevicePickerSheet() {
  if (!devicePickerSheet) return;
  devicePickerSheet.classList.add("hidden");
  devicePickerTrigger?.setAttribute("aria-expanded", "false");
}

if (devicePickerTrigger && devicePickerSheet) {
  devicePickerTrigger.onclick = () => openDevicePickerSheet();
  devicePickerCloseBtn?.addEventListener("click", () => closeDevicePickerSheet());
  devicePickerSheet.addEventListener("click", (e) => {
    if (e.target === devicePickerSheet) closeDevicePickerSheet();
  });
}

function renderDevicePickerSheet() {
  if (!devicePickerListEl) return;
  devicePickerListEl.innerHTML = "";
  for (const peer of trustedPeers) {
    const li = document.createElement("li");
    const btn = document.createElement("button");
    btn.type = "button";
    const isActive = peer.id === selectedPeerId;
    btn.className = `device-picker-item${isActive ? " active" : ""}`;
    const online = onlinePeerIds.has(peer.id);
    const isDefault = defaultPeerId === peer.id;
    const defaultBadge = isDefault ? `<span class="pill-badge badge-default">Principal</span>` : "";
    const checkSvg = isActive
      ? `<svg class="icon-svg device-picker-check" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"></polyline></svg>`
      : "";
    btn.innerHTML = `<span class="status-dot ${online ? "online" : "offline"}" data-peer-dot="${escapeHtml(peer.id)}" title="${online ? "En línea" : "Sin respuesta"}"></span><span class="device-picker-item-name">${escapeHtml(peer.name)}</span>${defaultBadge}${osBadgeHtml(peer.platform, true)}${checkSvg}`;
    btn.onclick = () => {
      selectCarouselPeer(peer.id, false);
      closeDevicePickerSheet();
    };
    li.appendChild(btn);
    devicePickerListEl.appendChild(li);
  }
}

function renderDeviceCarousel() {
  devicePickerEmptyEl?.classList.toggle("hidden", trustedPeers.length > 0);

  if (trustedPeers.length === 0) {
    renderDevicePickerSheet();
    selectCarouselPeer(null, false);
    return;
  }

  const nextId =
    selectedPeerId && trustedPeers.some((p) => p.id === selectedPeerId)
      ? selectedPeerId
      : defaultPeerId && trustedPeers.some((p) => p.id === defaultPeerId)
        ? defaultPeerId
        : trustedPeers[0].id;
  selectCarouselPeer(nextId, false);
}

async function sendFilesToTrustedPeer(
  peer: TrustedPeerDto,
  triggerBtn: HTMLButtonElement,
  explicitPaths?: string[],
): Promise<boolean> {
  try {
    let paths: string[];
    if (explicitPaths && explicitPaths.length > 0) {
      paths = [...explicitPaths];
    } else if (pendingSharedFiles.length > 0) {
      paths = [...pendingSharedFiles];
      pendingSharedFiles = [];
      updateShareBanner();
    } else {
      const selected = await open({ multiple: true });
      if (!selected) return false;
      paths = Array.isArray(selected) ? selected : [selected];
    }
    triggerBtn.disabled = true;
    showTransferCard();
    statusTextEl.textContent = `Enviando ${paths.length} archivo(s) a ${peer.name}...`;
    progressBarEl.style.width = "0%";
    await invoke("send_files_to_trusted_peer", { peerId: peer.id, paths });
    progressBarEl.style.width = "100%";
    statusTextEl.textContent = `Enviado a ${peer.name} (BLAKE3 OK).`;
    scheduleHideTransferCard();
    return true;
  } catch (err) {
    showTransferCard();
    statusTextEl.textContent = `Error al enviar: ${String(err)}`;
    scheduleHideTransferCard(4000);
    return false;
  } finally {
    triggerBtn.disabled = false;
  }
}

function applyOnlineDotsToDom() {
  document.querySelectorAll<HTMLElement>("[data-peer-dot]").forEach((dot) => {
    const id = dot.dataset.peerDot;
    const online = Boolean(id && onlinePeerIds.has(id));
    dot.classList.toggle("online", online);
    dot.classList.toggle("offline", !online);
    dot.title = online ? "En línea" : "Sin respuesta";
  });
  const selected = getSelectedPeer();
  if (selected) {
    const online = onlinePeerIds.has(selected.id);
    selectedDeviceDotEl.classList.toggle("online", online);
    selectedDeviceDotEl.classList.toggle("offline", !online);
    selectedDeviceDotEl.title = online ? "En línea" : "Sin respuesta";
  }
}

async function refreshOnlineStatus() {
  if (trustedPeers.length === 0) {
    onlinePeerIds = new Set();
    return;
  }
  if (onlineRefreshInFlight) return;
  onlineRefreshInFlight = true;
  try {
    const onlineIds = await invoke<string[]>("check_trusted_peers_online");
    onlinePeerIds = new Set(onlineIds);
    applyOnlineDotsToDom();
  } catch {
    // ignore transient probe errors
  } finally {
    onlineRefreshInFlight = false;
  }
}

function renderScannedPeers(peers: PeerDto[]) {
  lastScannedPeers = peers;
  const unpaired = peers.filter((p) => !trustedPeers.some((tp) => tp.id === p.id));
  peersListEl.innerHTML = "";
  if (unpaired.length === 0) {
    peersListEl.innerHTML = '<li class="muted">No hay dispositivos nuevos en la LAN o VPN.</li>';
    return;
  }
  for (const peer of unpaired) {
    const li = document.createElement("li");
    li.className = "list-item";
    const addr = `${peer.addrs[0]}:${peer.port}`;
    const addrBadges = peer.addrs.map((ip) => ipBadgeGroupHtml(ip, peer.port)).join("");
    li.innerHTML = `<div class="device-badges-row"><strong>${escapeHtml(peer.name)}</strong>${addrBadges}${osBadgeHtml(peer.platform, true)}</div>`;

    const actions = document.createElement("div");
    actions.className = "item-actions";

    const pairBtn = document.createElement("button");
    pairBtn.className = "btn primary btn-inline-icon";
    pairBtn.innerHTML = `<svg class="icon-svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"></path><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"></path></svg><span>Emparejar</span>`;
    pairBtn.onclick = async () => {
      pairBtn.disabled = true;
      statusTextEl.textContent = `Emparejando con ${peer.name}...`;
      try {
        await invoke("pair_peer", { addr });
        statusTextEl.textContent = `Emparejado permanentemente con ${peer.name}.`;
        try {
    defaultPeerId = await invoke<string | null>("get_default_peer");
  } catch {
    defaultPeerId = null;
  }

  await refreshTrusted();
      } catch (err) {
        statusTextEl.textContent = `Error al emparejar: ${String(err)}`;
      } finally {
        pairBtn.disabled = false;
      }
    };

    actions.append(pairBtn);
    li.appendChild(actions);
    peersListEl.appendChild(li);
  }
}

async function refreshTrusted() {
  const peers = await invoke<TrustedPeerDto[]>("list_trusted_peers");
  trustedPeers = peers;
  trustedListEl.innerHTML = "";

  renderDeviceCarousel();
  if (lastScannedPeers.length > 0) {
    renderScannedPeers(lastScannedPeers);
  }
  openShareTargetModal();

  if (peers.length === 0) {
    trustedListEl.innerHTML = '<li class="muted">Sin dispositivos emparejados.</li>';
    return;
  }
  for (const peer of peers) {
    const li = document.createElement("li");
    li.className = "list-item trusted-item";
    const online = onlinePeerIds.has(peer.id);
    li.innerHTML = `<div class="device-badges-row"><span class="status-dot ${online ? "online" : "offline"}" data-peer-dot="${escapeHtml(peer.id)}" title="${online ? "En línea" : "Sin respuesta"}"></span><strong>${escapeHtml(peer.name)}</strong>${osBadgeHtml(peer.platform, true)}</div>`;

    const actions = document.createElement("div");
    actions.className = "item-actions-grid";

    const sendBtn = document.createElement("button");
    sendBtn.className = "btn primary btn-inline-icon";
    sendBtn.innerHTML = `<svg class="icon-svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path><polyline points="17 8 12 3 7 8"></polyline><line x1="12" y1="3" x2="12" y2="15"></line></svg><span>Enviar</span>`;
    sendBtn.onclick = () => void sendFilesToTrustedPeer(peer, sendBtn);

    const unpairBtn = document.createElement("button");
    unpairBtn.className = "btn danger btn-inline-icon";
    unpairBtn.innerHTML = `<svg class="icon-svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m18.84 12.25 1.72-1.71h-.02a5.004 5.004 0 0 0-.12-7.07 5.006 5.006 0 0 0-6.95 0l-1.72 1.71"></path><path d="m5.17 11.75-1.71 1.71a5.004 5.004 0 0 0 .12 7.07 5.006 5.006 0 0 0 6.95 0l1.71-1.71"></path><line x1="8" y1="2" x2="8" y2="5"></line><line x1="2" y1="8" x2="5" y2="8"></line><line x1="16" y1="19" x2="16" y2="22"></line><line x1="19" y1="16" x2="22" y2="16"></line></svg><span>Desvincular</span>`;
    unpairBtn.onclick = () => {
      requestUnpairWithConfirmation(peer);
    };

    actions.append(sendBtn, unpairBtn);
    li.appendChild(actions);
    trustedListEl.appendChild(li);
  }

  void refreshOnlineStatus();
}

async function scanPeers() {
  if (scanInFlight) return;
  scanInFlight = true;
  lastForegroundScanAt = Date.now();
  scanBtn.disabled = true;
  const scanLabel = scanBtn.querySelector<HTMLSpanElement>(".btn-label");
  if (scanLabel) scanLabel.textContent = "Buscando...";
  try {
    const peers = await invoke<PeerDto[]>("scan_peers");
    for (const p of peers) {
      if (trustedPeers.some((tp) => tp.id === p.id)) {
        onlinePeerIds.add(p.id);
      }
    }
    applyOnlineDotsToDom();
    renderScannedPeers(peers);
  } catch (err) {
    statusTextEl.textContent = `Error al buscar dispositivos: ${String(err)}`;
  } finally {
    scanInFlight = false;
    scanBtn.disabled = false;
    if (scanLabel) scanLabel.textContent = "Buscar";
  }
}

async function reconnectSelectedPeerInForeground() {
  if (document.visibilityState !== "visible" || reconnectInFlight || trustedPeers.length === 0) {
    return;
  }
  reconnectInFlight = true;
  try {
    await refreshOnlineStatus();
    const selected = getSelectedPeer();
    if (!selected) return;

    if (!onlinePeerIds.has(selected.id) && Date.now() - lastForegroundScanAt >= 15000) {
      await scanPeers();
    }

    if (
      desiredSyncPeerId === selected.id &&
      !clipboardSyncStatus.active &&
      onlinePeerIds.has(selected.id)
    ) {
      try {
        await invoke("start_clipboard_sync", { peerId: selected.id });
      } catch {
        // will retry on next foreground tick
      }
    }
  } finally {
    reconnectInFlight = false;
  }
}

async function refreshDownloadDir() {
  if (!downloadDirLabelEl) return;
  try {
    const dir = await invoke<string>("get_download_dir");
    downloadDirLabelEl.textContent = dir || "Downloads/SBridge";
    downloadDirLabelEl.title = dir;
    if (downloadDirInput) downloadDirInput.value = dir;
  } catch {
    // ignore
  }
}

if (downloadDirChangeBtn) {
  downloadDirChangeBtn.onclick = async () => {
    if (currentPlatform === "android") {
      try {
        await invoke("pick_download_dir");
        const started = Date.now();
        while (Date.now() - started < 120_000) {
          await new Promise((r) => setTimeout(r, 350));
          const result = await invoke<string>("take_picked_download_dir");
          if (result === "__pending__") continue;
          if (result && result.trim()) {
            const saved = await invoke<string>("set_download_dir", { path: result.trim() });
            if (downloadDirLabelEl) {
              downloadDirLabelEl.textContent = saved;
              downloadDirLabelEl.title = saved;
            }
            await refreshReceived();
          }
          return;
        }
        return;
      } catch {
        // fall through to manual input if picker fails
      }
    } else {
      try {
        const picked = await open({ directory: true, multiple: false });
        if (typeof picked === "string" && picked.trim()) {
          const saved = await invoke<string>("set_download_dir", { path: picked });
          if (downloadDirLabelEl) {
            downloadDirLabelEl.textContent = saved;
            downloadDirLabelEl.title = saved;
          }
          await refreshReceived();
          return;
        }
      } catch {
        // fall through to manual input
      }
    }
    downloadDirEditBox?.classList.toggle("hidden");
    if (downloadDirEditBox && !downloadDirEditBox.classList.contains("hidden")) {
      downloadDirInput?.focus();
    }
  };
}

if (downloadDirSaveBtn && downloadDirInput) {
  downloadDirSaveBtn.onclick = async () => {
    downloadDirSaveBtn.disabled = true;
    try {
      const saved = await invoke<string>("set_download_dir", { path: downloadDirInput.value });
      if (downloadDirLabelEl) {
        downloadDirLabelEl.textContent = saved;
        downloadDirLabelEl.title = saved;
      }
      downloadDirEditBox?.classList.add("hidden");
      await refreshReceived();
    } catch (err) {
      statusTextEl.textContent = `Error cambiando carpeta: ${String(err)}`;
    } finally {
      downloadDirSaveBtn.disabled = false;
    }
  };
}

if (downloadDirResetBtn) {
  downloadDirResetBtn.onclick = async () => {
    try {
      const saved = await invoke<string>("set_download_dir", { path: "" });
      if (downloadDirLabelEl) {
        downloadDirLabelEl.textContent = saved;
        downloadDirLabelEl.title = saved;
      }
      if (downloadDirInput) downloadDirInput.value = saved;
      downloadDirEditBox?.classList.add("hidden");
      await refreshReceived();
    } catch (err) {
      statusTextEl.textContent = `Error restableciendo carpeta: ${String(err)}`;
    }
  };
}

let receivedFilesCache: ReceivedFileDto[] = [];
let receivedFolderGroups: Array<{ folder: string; files: ReceivedFileDto[] }> = [];
let receivedFolderIndex = 0;

function extractReceivedFolder(fileName: string): { folder: string; displayName: string } {
  const normalized = fileName.replace(/\\/g, "/");
  const slashIdx = normalized.indexOf("/");
  if (slashIdx <= 0) {
    return { folder: "General", displayName: normalized };
  }
  return {
    folder: normalized.slice(0, slashIdx).trim() || "General",
    displayName: normalized.slice(slashIdx + 1) || normalized,
  };
}

function groupReceivedFilesByFolder(
  files: ReceivedFileDto[],
): Array<{ folder: string; files: ReceivedFileDto[] }> {
  const map = new Map<string, ReceivedFileDto[]>();
  for (const file of files) {
    const { folder } = extractReceivedFolder(file.name);
    const bucket = map.get(folder);
    if (bucket) {
      bucket.push(file);
    } else {
      map.set(folder, [file]);
    }
  }
  return Array.from(map.entries()).map(([folder, items]) => ({ folder, files: items }));
}

function renderReceivedFiles() {
  receivedListEl.innerHTML = "";
  if (receivedFolderGroups.length === 0) {
    receivedListEl.innerHTML = '<li class="muted">Sin archivos recibidos.</li>';
    receivedPaginationEl.classList.add("hidden");
    return;
  }

  const totalFolders = receivedFolderGroups.length;
  if (receivedFolderIndex >= totalFolders) receivedFolderIndex = totalFolders - 1;
  if (receivedFolderIndex < 0) receivedFolderIndex = 0;

  const activeGroup = receivedFolderGroups[receivedFolderIndex];

  const header = document.createElement("li");
  header.className = "history-group-header";
  header.innerHTML = `<strong>${escapeHtml(activeGroup.folder)}</strong><span class="history-group-count">${activeGroup.files.length}</span>`;
  receivedListEl.appendChild(header);

  for (const file of activeGroup.files) {
    const { displayName } = extractReceivedFolder(file.name);
    const li = document.createElement("li");
    li.className = "list-item received-item";

    const info = document.createElement("div");
    info.className = "received-item-info";
    const nameEl = document.createElement("strong");
    nameEl.className = "received-file-name";
    nameEl.textContent = displayName;
    const sizeEl = document.createElement("span");
    sizeEl.className = "received-file-size";
    sizeEl.textContent = formatBytes(file.size);
    info.append(nameEl, sizeEl);

    const actions = document.createElement("div");
    actions.className = "item-actions-grid";

    const openBtn = document.createElement("button");
    openBtn.className = "btn primary btn-inline-icon";
    openBtn.innerHTML = `<svg class="icon-svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"></path><polyline points="15 3 21 3 21 9"></polyline><line x1="10" y1="14" x2="21" y2="3"></line></svg><span>Abrir</span>`;
    openBtn.onclick = async () => {
      try {
        await invoke("open_received_file", { path: file.path });
      } catch (err) {
        statusTextEl.textContent = `No se pudo abrir: ${String(err)}`;
      }
    };

    const delBtn = document.createElement("button");
    delBtn.className = "btn danger btn-inline-icon";
    delBtn.innerHTML = `<svg class="icon-svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="3 6 5 6 21 6"></polyline><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"></path><path d="M10 11v6"></path><path d="M14 11v6"></path></svg><span>Eliminar</span>`;
    delBtn.onclick = async () => {
      try {
        await invoke("delete_received_file", { path: file.path });
        await refreshReceived();
      } catch (err) {
        statusTextEl.textContent = `Error al eliminar: ${String(err)}`;
      }
    };

    actions.append(openBtn, delBtn);
    li.append(info, actions);
    receivedListEl.appendChild(li);
  }

  if (totalFolders <= 1) {
    receivedPaginationEl.classList.add("hidden");
    return;
  }

  receivedPaginationEl.classList.remove("hidden");
  receivedPrevBtn.disabled = receivedFolderIndex <= 0;
  receivedNextBtn.disabled = receivedFolderIndex >= totalFolders - 1;

  receivedPageButtonsEl.innerHTML = "";
  receivedFolderGroups.forEach((group, idx) => {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = idx === receivedFolderIndex ? "btn page-btn folder-page-btn active" : "btn page-btn folder-page-btn";
    btn.textContent = group.folder;
    btn.setAttribute("aria-label", `Carpeta ${group.folder} (${group.files.length} archivos)`);
    if (idx === receivedFolderIndex) {
      btn.setAttribute("aria-current", "page");
    }
    btn.onclick = () => {
      if (receivedFolderIndex !== idx) {
        receivedFolderIndex = idx;
        renderReceivedFiles();
      }
    };
    receivedPageButtonsEl.appendChild(btn);
  });
}

receivedPrevBtn.onclick = () => {
  if (receivedFolderIndex > 0) {
    receivedFolderIndex -= 1;
    renderReceivedFiles();
  }
};

receivedNextBtn.onclick = () => {
  if (receivedFolderIndex < receivedFolderGroups.length - 1) {
    receivedFolderIndex += 1;
    renderReceivedFiles();
  }
};

async function updateFilesE2eInfo() {
  if (!filesE2eInfoBox) return;
  try {
    const customRelay = (await invoke<string>("get_push_relay_url")).trim();
    if (customRelay) {
      filesE2eInfoBox.textContent =
        `Relay FCM propio configurado (${customRelay}). Los archivos sin conexión P2P se enviarán cifrados E2E a través de tu servidor.`;
    } else {
      filesE2eInfoBox.textContent =
        "El envío de archivos E2E sin conexión (FCM) requiere configurar tu propio servidor relay con FCM en Ajustes. Mientras tanto, la transferencia P2P por LAN y Tailscale funciona normalmente.";
    }
  } catch {
    filesE2eInfoBox.textContent =
      "El envío de archivos E2E sin conexión (FCM) requiere configurar tu propio servidor relay con FCM en Ajustes. Mientras tanto, la transferencia P2P por LAN y Tailscale funciona normalmente.";
  }
}

filesE2eInfoBtn?.addEventListener("click", () => {
  if (!filesE2eInfoBox || !filesE2eInfoBtn) return;
  const willShow = filesE2eInfoBox.classList.contains("hidden");
  filesE2eInfoBox.classList.toggle("hidden", !willShow);
  filesE2eInfoBtn.setAttribute("aria-expanded", willShow ? "true" : "false");
  if (willShow) {
    void updateFilesE2eInfo();
  }
});

async function refreshReceived() {
  void refreshDownloadDir();
  receivedFilesCache = await invoke<ReceivedFileDto[]>("list_received_files");
  const prevFolder = receivedFolderGroups[receivedFolderIndex]?.folder;
  receivedFolderGroups = groupReceivedFilesByFolder(receivedFilesCache);
  if (prevFolder) {
    const idx = receivedFolderGroups.findIndex((g) => g.folder === prevFolder);
    receivedFolderIndex = idx >= 0 ? idx : 0;
  } else {
    receivedFolderIndex = 0;
  }
  renderReceivedFiles();
}

scanBtn.onclick = () => void scanPeers();
refreshTrustedBtn.onclick = () => void refreshTrusted();
refreshReceivedBtn.onclick = () => void refreshReceived();

manualPairBtn.onclick = async () => {
  const addr = manualAddrInput.value.trim();
  if (!addr) {
    statusTextEl.textContent = "Escribe una IP o nombre MagicDNS (ej. 100.125.193.24).";
    return;
  }
  manualPairBtn.disabled = true;
  statusTextEl.textContent = `Emparejando con ${addr}...`;
  try {
    const peerName = await invoke<string>("pair_peer", { addr });
    statusTextEl.textContent = `Emparejado permanentemente con ${peerName}.`;
    manualAddrInput.value = "";
    try {
    defaultPeerId = await invoke<string | null>("get_default_peer");
  } catch {
    defaultPeerId = null;
  }

  await refreshTrusted();
  } catch (err) {
    statusTextEl.textContent = `Error al emparejar: ${String(err)}`;
  } finally {
    manualPairBtn.disabled = false;
  }
};

function applyClipboardSyncStatus(status: ClipboardSyncStatusEvent) {
  clipboardSyncStatus = status;
  if (status.active && status.peerId) {
    desiredSyncPeerId = status.peerId;
  }
  const peer = getSelectedPeer();
  const hasSelected = Boolean(peer);
  const hideSync = isBothAndroid(peer) && !status.active;
  clipboardSyncBtn.classList.toggle("hidden", hideSync);
  if (status.active && status.peerName) {
    clipboardStatusEl.textContent = `Sincronización activa con ${status.peerName}`;
    clipboardDisconnectBtn.classList.remove("hidden");
    clipboardSyncBtn.disabled = true;
  } else {
    clipboardStatusEl.textContent = "Sincronización inactiva.";
    clipboardDisconnectBtn.classList.add("hidden");
    clipboardSyncBtn.disabled = !hasSelected || hideSync;
  }
  updateSelectedDeviceSyncState();
}

ctrlDefaultBtn.onclick = async () => {
  const peer = getSelectedPeer();
  if (!peer) return;
  const nextDefault = defaultPeerId === peer.id ? null : peer.id;
  ctrlDefaultBtn.disabled = true;
  try {
    defaultPeerId = await invoke<string | null>("set_default_peer", { peerId: nextDefault });
    ctrlStatusEl.textContent = defaultPeerId
      ? `${peer.name} fijado como dispositivo principal por defecto.`
      : `${peer.name} ya no es el dispositivo principal.`;
    renderDeviceCarousel();
  } catch (err) {
    ctrlStatusEl.textContent = `Error al fijar dispositivo principal: ${String(err)}`;
  } finally {
    ctrlDefaultBtn.disabled = !getSelectedPeer();
  }
};

ctrlSendFilesBtn.onclick = async () => {
  const peer = getSelectedPeer();
  if (!peer) return;
  ctrlStatusEl.textContent = `Preparando envío a ${peer.name}...`;
  const ok = await sendFilesToTrustedPeer(peer, ctrlSendFilesBtn);
  ctrlStatusEl.textContent = ok
    ? `Archivo(s) enviados a ${peer.name}.`
    : statusTextEl.textContent;
};

function requestUnpairWithConfirmation(peer: TrustedPeerDto) {
  activeOfferId = null;
  pendingUnpairPeer = peer;
  offerTitle.textContent = `Desvincular ${peer.name}`;
  offerDesc.innerHTML = `¿Seguro que quieres desvincular a <strong>${escapeHtml(peer.name)}</strong> ${osBadgeHtml(peer.platform)}? Se eliminará en ambos dispositivos y volverá a pedir confirmación al reconectar.`;
  offerAcceptBtn.textContent = "Desvincular";
  offerModal.classList.remove("hidden");
}

ctrlUnpairBtn.onclick = () => {
  const peer = getSelectedPeer();
  if (!peer) return;
  requestUnpairWithConfirmation(peer);
};

clipboardSendBtn.onclick = async () => {
  const peer = getSelectedPeer();
  if (!peer) {
    clipboardStatusEl.textContent = "Selecciona un dispositivo primero.";
    return;
  }
  clipboardSendBtn.disabled = true;
  clipboardStatusEl.textContent = `Enviando portapapeles a ${peer.name}...`;
  try {
    await invoke("push_clipboard_to_peer", { peerId: peer.id, text: null });
    clipboardStatusEl.textContent = `Portapapeles enviado a ${peer.name}.`;
  } catch (err) {
    clipboardStatusEl.textContent = `Error al enviar portapapeles: ${String(err)}`;
  } finally {
    clipboardSendBtn.disabled = false;
  }
};

clipboardSyncBtn.onclick = async () => {
  const peer = getSelectedPeer();
  if (!peer) {
    clipboardStatusEl.textContent = "Selecciona un dispositivo primero.";
    return;
  }
  clipboardSyncBtn.disabled = true;
  clipboardStatusEl.textContent = `Conectando sincronización con ${peer.name}...`;
  try {
    await invoke("start_clipboard_sync", { peerId: peer.id });
  } catch (err) {
    clipboardStatusEl.textContent = `Error al iniciar sincronización: ${String(err)}`;
    clipboardSyncBtn.disabled = false;
  }
};

clipboardDisconnectBtn.onclick = async () => {
  desiredSyncPeerId = null;
  try {
    await invoke("stop_clipboard_sync");
  } catch (err) {
    clipboardStatusEl.textContent = `Error al desconectar: ${String(err)}`;
  }
};

const MEDIA_ACTION_LABELS: Record<MediaButtonAction, string> = {
  play_pause: "Play / Pausa",
  next: "Siguiente",
  previous: "Anterior",
  stop: "Stop",
  volume_up: "Subir volumen",
  volume_down: "Bajar volumen",
  mute: "Silenciar",
};

function formatMediaTime(ms: number): string {
  const totalSecs = Math.max(0, Math.floor(ms / 1000));
  const hours = Math.floor(totalSecs / 3600);
  const mins = Math.floor((totalSecs % 3600) / 60);
  const secs = totalSecs % 60;
  if (hours > 0) {
    return `${hours}:${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
  }
  return `${mins}:${String(secs).padStart(2, "0")}`;
}

let mediaTimelinePlaying = false;
let mediaTimelinePosMs = 0;
let mediaTimelineDurMs = 0;
let mediaSeekDragging = false;
let mediaEndRefreshScheduled = false;
let mediaRefreshInFlight = false;

setInterval(() => {
  if (!mediaTimelinePlaying || mediaSeekDragging || mediaTimelineDurMs <= 0) return;
  mediaTimelinePosMs = Math.min(mediaTimelineDurMs, mediaTimelinePosMs + 1000);
  mediaSeekSliderEl.value = String(mediaTimelinePosMs);
  mediaPosLabelEl.textContent = formatMediaTime(mediaTimelinePosMs);
  if (mediaTimelinePosMs >= mediaTimelineDurMs && !mediaEndRefreshScheduled) {
    mediaEndRefreshScheduled = true;
    setTimeout(() => {
      void refreshSelectedPeerMediaStatus();
    }, 450);
  }
}, 1000);

setInterval(() => {
  if (document.visibilityState !== "visible") return;
  if (mediaSeekDragging || mediaRefreshInFlight) return;
  if (!getSelectedPeer()) return;
  void refreshSelectedPeerMediaStatus();
}, 4000);

function applyMediaStatus(status: MediaStatusDto | null) {
  mediaEndRefreshScheduled = false;
  mediaNpDotEl.classList.remove("playing", "paused");
  if (!status || !status.active) {
    mediaNpTitleEl.textContent = "Sin reproducción detectada";
    mediaNpMetaEl.textContent = "";
    mediaNpCoverEl.classList.add("hidden");
    mediaNpCoverEl.removeAttribute("src");
    mediaTimelineEl.classList.add("hidden");
    mediaTimelinePlaying = false;
    mediaTimelinePosMs = 0;
    mediaTimelineDurMs = 0;
    return;
  }
  mediaNpDotEl.classList.add(status.isPlaying ? "playing" : "paused");
  mediaNpTitleEl.textContent = status.title || (status.isPlaying ? "Reproduciendo" : "En pausa");
  const stateLabel = status.isPlaying ? "Reproduciendo" : "En pausa";
  const parts = [status.artist, status.player, stateLabel].filter((p) => p && p.trim().length > 0);
  mediaNpMetaEl.textContent = parts.join(" • ");
  if (status.artworkBase64) {
    mediaNpCoverEl.src = `data:image/jpeg;base64,${status.artworkBase64}`;
    mediaNpCoverEl.classList.remove("hidden");
  } else {
    mediaNpCoverEl.classList.add("hidden");
    mediaNpCoverEl.removeAttribute("src");
  }

  const dur = status.durationMs ?? 0;
  const pos = status.positionMs ?? 0;
  if (dur > 0) {
    mediaTimelineDurMs = dur;
    mediaTimelinePosMs = Math.min(dur, Math.max(0, pos));
    mediaTimelinePlaying = status.isPlaying;
    if (!mediaSeekDragging) {
      mediaSeekSliderEl.max = String(dur);
      mediaSeekSliderEl.value = String(mediaTimelinePosMs);
      mediaPosLabelEl.textContent = formatMediaTime(mediaTimelinePosMs);
    }
    mediaDurLabelEl.textContent = formatMediaTime(dur);
    mediaTimelineEl.classList.remove("hidden");
  } else {
    mediaTimelinePlaying = false;
    mediaTimelineDurMs = 0;
    mediaTimelinePosMs = 0;
    mediaTimelineEl.classList.add("hidden");
  }
}

mediaSeekSliderEl.addEventListener("input", () => {
  mediaSeekDragging = true;
  mediaPosLabelEl.textContent = formatMediaTime(Number(mediaSeekSliderEl.value));
});

mediaSeekSliderEl.addEventListener("change", async () => {
  const targetMs = Math.max(0, Math.round(Number(mediaSeekSliderEl.value)));
  mediaSeekDragging = false;
  mediaTimelinePosMs = targetMs;
  const peer = getSelectedPeer();
  if (!peer) return;
  try {
    await invoke("send_media_control_to_peer", {
      peerId: peer.id,
      action: { seek: { position_ms: targetMs } },
    });
    mediaStatusEl.textContent = `Tiempo ajustado a ${formatMediaTime(targetMs)} en ${peer.name}.`;
    setTimeout(() => {
      void refreshSelectedPeerMediaStatus();
    }, 220);
  } catch (err) {
    mediaStatusEl.textContent = `Error al ajustar tiempo: ${String(err)}`;
  }
});

async function refreshSelectedPeerMediaStatus() {
  const peer = getSelectedPeer();
  if (!peer) {
    applyMediaStatus(null);
    void invoke("set_active_media_peer", { peerId: null }).catch(() => {});
    return;
  }
  if (mediaRefreshInFlight) return;
  mediaRefreshInFlight = true;
  try {
    const status = await invoke<MediaStatusDto>("get_peer_media_status", { peerId: peer.id });
    if (getSelectedPeer()?.id === peer.id) {
      applyMediaStatus(status);
    }
  } catch {
    if (getSelectedPeer()?.id === peer.id) {
      applyMediaStatus(null);
    }
  } finally {
    mediaRefreshInFlight = false;
  }
}

mediaRefreshBtn.onclick = () => {
  void refreshSelectedPeerMediaStatus();
};

for (const btn of mediaActionBtns) {
  btn.onclick = async () => {
    const peer = getSelectedPeer();
    const action = btn.dataset.mediaAction as MediaButtonAction | undefined;
    if (!peer || !action) {
      mediaStatusEl.textContent = "Selecciona un dispositivo primero.";
      return;
    }
    const label = MEDIA_ACTION_LABELS[action];
    btn.disabled = true;
    mediaStatusEl.textContent = `Enviando "${label}" a ${peer.name}...`;
    try {
      await invoke("send_media_control_to_peer", { peerId: peer.id, action });
      mediaStatusEl.textContent = `"${label}" enviado a ${peer.name}.`;
      setTimeout(() => {
        void refreshSelectedPeerMediaStatus();
      }, 220);
    } catch (err) {
      mediaStatusEl.textContent = `Error multimedia: ${String(err)}`;
    } finally {
      btn.disabled = !getSelectedPeer();
    }
  };
}

let pointerFlushInFlight = false;
let pendingDx = 0;
let pendingDy = 0;
let activeTrackPointerId: number | null = null;
let lastTrackX = 0;
let lastTrackY = 0;
let trackDownAt = 0;
let trackMovedDist = 0;
let lastTapUpAt = 0;
let isDraggingWithLeftButton = false;

async function sendPointerAction(action: PointerAction) {
  const peer = getSelectedDesktopPeer();
  if (!peer) return;
  try {
    await invoke("send_pointer_control_to_peer", { peerId: peer.id, action });
  } catch (err) {
    pointerStatusEl.textContent = `Error puntero: ${String(err)}`;
  }
}

async function flushPointerMove() {
  if (pointerFlushInFlight) return;
  if (pendingDx === 0 && pendingDy === 0) return;

  const dx = Math.round(pendingDx);
  const dy = Math.round(pendingDy);
  pendingDx -= dx;
  pendingDy -= dy;
  if (dx === 0 && dy === 0) return;

  pointerFlushInFlight = true;
  try {
    await sendPointerAction({ kind: "move", dx, dy });
  } finally {
    pointerFlushInFlight = false;
    if (Math.abs(pendingDx) >= 1 || Math.abs(pendingDy) >= 1) {
      void flushPointerMove();
    }
  }
}

pointerPadEl.addEventListener("pointerdown", (e) => {
  if (!getSelectedDesktopPeer()) return;
  activeTrackPointerId = e.pointerId;
  lastTrackX = e.clientX;
  lastTrackY = e.clientY;
  trackDownAt = performance.now();
  trackMovedDist = 0;
  pointerPadEl.classList.add("active");
  pointerPadEl.setPointerCapture(e.pointerId);

  if (lastTapUpAt > 0 && trackDownAt - lastTapUpAt < 300) {
    isDraggingWithLeftButton = true;
    lastTapUpAt = 0;
    void sendPointerAction({ kind: "button_down", button: "left" });
    pointerStatusEl.textContent = "Arrastrando con clic izquierdo...";
  }
});

interface PointerSensitivityOption {
  value: number;
  label: string;
  desc: string;
}

const POINTER_SENSITIVITY_OPTIONS: PointerSensitivityOption[] = [
  { value: 1, label: "1x", desc: "Precisa, velocidad normal" },
  { value: 1.5, label: "1.5x", desc: "Equilibrada (por defecto)" },
  { value: 2.5, label: "2.5x", desc: "Rápida, para pantallas grandes" },
];

let selectedPointerSensitivity = 1.5;

function updatePointerSensitivityTrigger() {
  const option =
    POINTER_SENSITIVITY_OPTIONS.find((opt) => opt.value === selectedPointerSensitivity) ??
    POINTER_SENSITIVITY_OPTIONS[1];
  if (pointerSensitivityLabelEl) {
    pointerSensitivityLabelEl.textContent = option.label;
  }
}

function closePointerSensitivitySheet() {
  if (!pointerSensitivitySheet) return;
  pointerSensitivitySheet.classList.add("hidden");
  pointerSensitivityTrigger?.setAttribute("aria-expanded", "false");
}

function renderPointerSensitivitySheet() {
  if (!pointerSensitivityListEl) return;
  pointerSensitivityListEl.innerHTML = "";
  for (const opt of POINTER_SENSITIVITY_OPTIONS) {
    const li = document.createElement("li");
    const btn = document.createElement("button");
    btn.type = "button";
    const isActive = opt.value === selectedPointerSensitivity;
    btn.className = `device-picker-item${isActive ? " active" : ""}`;
    const checkSvg = isActive
      ? `<svg class="icon-svg device-picker-check" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"></polyline></svg>`
      : "";
    btn.innerHTML = `<span class="priority-item-text"><span class="device-picker-item-name">${escapeHtml(opt.label)}</span><span class="priority-item-desc">${escapeHtml(opt.desc)}</span></span>${checkSvg}`;
    btn.onclick = () => {
      selectedPointerSensitivity = opt.value;
      updatePointerSensitivityTrigger();
      closePointerSensitivitySheet();
    };
    li.appendChild(btn);
    pointerSensitivityListEl.appendChild(li);
  }
}

function openPointerSensitivitySheet() {
  if (!pointerSensitivitySheet) return;
  renderPointerSensitivitySheet();
  pointerSensitivitySheet.classList.remove("hidden");
  pointerSensitivityTrigger?.setAttribute("aria-expanded", "true");
}

if (pointerSensitivityTrigger && pointerSensitivitySheet) {
  updatePointerSensitivityTrigger();
  pointerSensitivityTrigger.onclick = () => openPointerSensitivitySheet();
  pointerSensitivityCloseBtn?.addEventListener("click", () => closePointerSensitivitySheet());
  pointerSensitivitySheet.addEventListener("click", (e) => {
    if (e.target === pointerSensitivitySheet) closePointerSensitivitySheet();
  });
}

pointerPadEl.addEventListener("pointermove", (e) => {
  if (activeTrackPointerId !== e.pointerId) return;
  const sens = selectedPointerSensitivity || 1.5;
  const rawDx = e.clientX - lastTrackX;
  const rawDy = e.clientY - lastTrackY;
  lastTrackX = e.clientX;
  lastTrackY = e.clientY;
  trackMovedDist += Math.hypot(rawDx, rawDy);
  pendingDx += rawDx * sens;
  pendingDy += rawDy * sens;
  if (Math.abs(pendingDx) >= 1 || Math.abs(pendingDy) >= 1) {
    void flushPointerMove();
  }
});

function handleTrackpadEnd(e: PointerEvent) {
  if (activeTrackPointerId !== e.pointerId) return;
  activeTrackPointerId = null;
  pointerPadEl.classList.remove("active");
  if (pointerPadEl.hasPointerCapture(e.pointerId)) {
    pointerPadEl.releasePointerCapture(e.pointerId);
  }

  if (isDraggingWithLeftButton) {
    isDraggingWithLeftButton = false;
    void sendPointerAction({ kind: "button_up", button: "left" });
    pointerStatusEl.textContent = "Arrastre finalizado.";
    return;
  }

  const now = performance.now();
  const elapsed = now - trackDownAt;
  if (trackMovedDist < 8 && elapsed < 260) {
    lastTapUpAt = now;
    void sendPointerAction({ kind: "click", button: "left" });
    pointerStatusEl.textContent = "Clic izquierdo enviado.";
  } else {
    lastTapUpAt = 0;
  }
}

pointerPadEl.addEventListener("pointerup", handleTrackpadEnd);
pointerPadEl.addEventListener("pointercancel", handleTrackpadEnd);

pointerLeftBtn.onclick = () => {
  void sendPointerAction({ kind: "click", button: "left" });
  pointerStatusEl.textContent = "Clic izquierdo enviado.";
};
pointerRightBtn.onclick = () => {
  void sendPointerAction({ kind: "click", button: "right" });
  pointerStatusEl.textContent = "Clic derecho enviado.";
};
pointerScrollUpBtn.onclick = () => {
  void sendPointerAction({ kind: "scroll", dx: 0, dy: -3 });
  pointerStatusEl.textContent = "Scroll arriba enviado.";
};
pointerScrollDownBtn.onclick = () => {
  void sendPointerAction({ kind: "scroll", dx: 0, dy: 3 });
  pointerStatusEl.textContent = "Scroll abajo enviado.";
};

interface NotifPriorityOption {
  value: "low" | "normal" | "high" | "urgent";
  label: string;
  desc: string;
}

const NOTIF_PRIORITY_OPTIONS: NotifPriorityOption[] = [
  { value: "low", label: "Prioridad baja", desc: "Silenciosa, sin interrumpir" },
  { value: "normal", label: "Prioridad normal", desc: "Aviso estándar del sistema" },
  { value: "high", label: "Prioridad alta", desc: "Notificación emergente" },
  { value: "urgent", label: "Urgente", desc: "Vibración reforzada" },
];

let selectedNotifPriority: NotifPriorityOption["value"] = "normal";

function updateNotifPriorityTrigger() {
  const option =
    NOTIF_PRIORITY_OPTIONS.find((opt) => opt.value === selectedNotifPriority) ??
    NOTIF_PRIORITY_OPTIONS[1];
  if (notifPriorityLabelEl) {
    notifPriorityLabelEl.textContent = option.label;
  }
  if (notifPriorityDotEl) {
    notifPriorityDotEl.className = `priority-dot priority-${option.value}`;
  }
}

function closeNotifPrioritySheet() {
  if (!notifPrioritySheet) return;
  notifPrioritySheet.classList.add("hidden");
  notifPriorityTrigger?.setAttribute("aria-expanded", "false");
}

function renderNotifPrioritySheet() {
  if (!notifPriorityListEl) return;
  notifPriorityListEl.innerHTML = "";
  for (const opt of NOTIF_PRIORITY_OPTIONS) {
    const li = document.createElement("li");
    const btn = document.createElement("button");
    btn.type = "button";
    const isActive = opt.value === selectedNotifPriority;
    btn.className = `device-picker-item${isActive ? " active" : ""}`;
    const checkSvg = isActive
      ? `<svg class="icon-svg device-picker-check" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"></polyline></svg>`
      : "";
    btn.innerHTML = `<span class="priority-dot priority-${opt.value}" aria-hidden="true"></span><span class="priority-item-text"><span class="device-picker-item-name">${escapeHtml(opt.label)}</span><span class="priority-item-desc">${escapeHtml(opt.desc)}</span></span>${checkSvg}`;
    btn.onclick = () => {
      selectedNotifPriority = opt.value;
      updateNotifPriorityTrigger();
      closeNotifPrioritySheet();
    };
    li.appendChild(btn);
    notifPriorityListEl.appendChild(li);
  }
}

function openNotifPrioritySheet() {
  if (!notifPrioritySheet) return;
  renderNotifPrioritySheet();
  notifPrioritySheet.classList.remove("hidden");
  notifPriorityTrigger?.setAttribute("aria-expanded", "true");
}

if (notifPriorityTrigger && notifPrioritySheet) {
  updateNotifPriorityTrigger();
  notifPriorityTrigger.onclick = () => openNotifPrioritySheet();
  notifPriorityCloseBtn?.addEventListener("click", () => closeNotifPrioritySheet());
  notifPrioritySheet.addEventListener("click", (e) => {
    if (e.target === notifPrioritySheet) closeNotifPrioritySheet();
  });
}

notifSendBtn.onclick = async () => {
  const peer = getSelectedPeer();
  if (!peer) {
    notifStatusEl.textContent = "Selecciona un dispositivo primero.";
    return;
  }
  const title = notifTitleInput.value.trim();
  const body = notifBodyInput.value.trim();
  const priority = selectedNotifPriority;
  if (!body) {
    notifStatusEl.textContent = "Escribe el mensaje de la notificación.";
    return;
  }
  notifSendBtn.disabled = true;
  notifStatusEl.textContent = `Enviando notificación a ${peer.name}...`;
  try {
    await invoke("send_push_notification", { peerId: peer.id, title, body, priority });
    notifStatusEl.textContent = `Notificación enviada a ${peer.name}.`;
    notifBodyInput.value = "";
  } catch (err) {
    notifStatusEl.textContent = `Error al enviar: ${String(err)}`;
  } finally {
    notifSendBtn.disabled = false;
  }
};

async function checkForUpdates(silent = false) {
  checkUpdateBtn.disabled = true;
  if (!silent) {
    updateStatusEl.textContent = "Comprobando actualizaciones en GitHub Releases...";
  }
  try {
    const info = await invoke<UpdateInfo>("check_update");
    if (info.updateAvailable && info.downloadUrl && info.fileName) {
      pendingUpdate = info;
      updateStatusEl.textContent = `Nueva versión disponible: v${info.latestVersion} (actual: v${info.currentVersion})`;
      installUpdateBtn.classList.remove("hidden");
    } else {
      pendingUpdate = null;
      installUpdateBtn.classList.add("hidden");
      if (!silent) {
        updateStatusEl.textContent = `Ya tienes la última versión (v${info.currentVersion}).`;
      } else {
        updateStatusEl.textContent = `Actualizado (v${info.currentVersion}) • GitHub Releases`;
      }
    }
  } catch (err) {
    if (!silent) {
      updateStatusEl.textContent = `Error al comprobar: ${String(err)}`;
    }
  } finally {
    checkUpdateBtn.disabled = false;
  }
}

checkUpdateBtn.onclick = () => void checkForUpdates(false);

installUpdateBtn.onclick = async () => {
  if (!pendingUpdate?.downloadUrl || !pendingUpdate.fileName) return;
  installUpdateBtn.disabled = true;
  checkUpdateBtn.disabled = true;
  updateProgressWrap.classList.remove("hidden");
  updateProgressBar.style.width = "0%";
  updateStatusEl.textContent = `Descargando ${pendingUpdate.fileName}...`;

  try {
    const res = await invoke<InstallResult>("download_and_install_update", {
      downloadUrl: pendingUpdate.downloadUrl,
      fileName: pendingUpdate.fileName,
    });
    updateProgressBar.style.width = "100%";
    updateStatusEl.textContent = res.installerLaunched
      ? "APK descargado. Abriendo instalador de Android..."
      : `APK descargado en: ${res.savedPath}`;
  } catch (err) {
    updateStatusEl.textContent = `Error en actualización: ${String(err)}`;
  } finally {
    installUpdateBtn.disabled = false;
    checkUpdateBtn.disabled = false;
  }
};

offerAcceptBtn.onclick = async () => {
  if (pendingUnpairPeer) {
    const peer = pendingUnpairPeer;
    pendingUnpairPeer = null;
    offerModal.classList.add("hidden");
    offerAcceptBtn.textContent = "Aceptar y emparejar";
    ctrlUnpairBtn.disabled = true;
    ctrlStatusEl.textContent = `Desvinculando ${peer.name} en ambos dispositivos...`;
    try {
      const res = await invoke<UnpairResultDto>("unpair_peer", { target: peer.id });
      try {
    defaultPeerId = await invoke<string | null>("get_default_peer");
  } catch {
    defaultPeerId = null;
  }

  await refreshTrusted();
      const msg = res.remoteConfirmed
        ? `${peer.name} desvinculado en ambos dispositivos.`
        : `${peer.name} desvinculado localmente (el otro dispositivo no respondió).`;
      ctrlStatusEl.textContent = msg;
      statusTextEl.textContent = msg;
    } catch (err) {
      ctrlStatusEl.textContent = `Error al desvincular: ${String(err)}`;
    } finally {
      ctrlUnpairBtn.disabled = false;
    }
    return;
  }
  if (!activeOfferId) return;
  await invoke("respond_to_offer", { offerId: activeOfferId, accept: true });
  activeOfferId = null;
  offerModal.classList.add("hidden");
  try {
    defaultPeerId = await invoke<string | null>("get_default_peer");
  } catch {
    defaultPeerId = null;
  }

  await refreshTrusted();
};

offerRejectBtn.onclick = async () => {
  if (pendingUnpairPeer) {
    pendingUnpairPeer = null;
    offerModal.classList.add("hidden");
    offerAcceptBtn.textContent = "Aceptar y emparejar";
    return;
  }
  if (!activeOfferId) return;
  await invoke("respond_to_offer", { offerId: activeOfferId, accept: false });
  activeOfferId = null;
  offerModal.classList.add("hidden");
};

async function init() {
  await loadDeviceInfo();
  try {
    defaultPeerId = await invoke<string | null>("get_default_peer");
  } catch {
    defaultPeerId = null;
  }

  await refreshTrusted();
  await refreshReceived();

  await listen<ProgressEvent>("sbridge://progress", (e) => {
    const { fileName, totalTransferred, totalBytes } = e.payload;
    const pct = totalBytes > 0 ? Math.round((totalTransferred * 100) / totalBytes) : 100;
    showTransferCard();
    progressBarEl.style.width = `${pct}%`;
    statusTextEl.textContent = `${fileName} — ${pct}%`;
  });

  await listen<TransferReceivedEvent>("sbridge://transfer-received", (e) => {
    const { peerName, fileCount } = e.payload;
    showTransferCard();
    progressBarEl.style.width = "100%";
    statusTextEl.textContent = `Recibido(s) ${fileCount} archivo(s) de ${peerName} (BLAKE3 OK).`;
    scheduleHideTransferCard();
    void refreshReceived();
  });

  await listen<ClipboardSyncStatusEvent>("sbridge://clipboard-sync-status", (e) => {
    applyClipboardSyncStatus(e.payload);
  });

const CLIPBOARD_HISTORY_PAGE_SIZE = 10;
let clipboardHistoryItems: ClipboardHistoryEntryDto[] = [];
let clipboardHistoryPage = 1;

const historyEditModal = document.getElementById("history-edit-modal");
const historyEditCloseBtn = document.getElementById("history-edit-close-btn") as HTMLButtonElement | null;
const historyEditTextarea = document.getElementById("history-edit-textarea") as HTMLTextAreaElement | null;
const historyEditCopyBtn = document.getElementById("history-edit-copy-btn") as HTMLButtonElement | null;
const historyEditShareBtn = document.getElementById("history-edit-share-btn") as HTMLButtonElement | null;

async function shareHistoryText(text: string) {
  if (!text) return;
  if (typeof navigator.share === "function") {
    try {
      await navigator.share({ text });
      return;
    } catch {
      // Fall back to sending/copying if dismissed or unsupported in WebView.
    }
  }
  const selected = getSelectedPeer();
  if (selected) {
    try {
      await invoke("copy_clipboard_history_item", { text });
      await invoke("send_clipboard_to_peer", { peerId: selected.id });
      clipboardHistoryStatusEl.textContent = `Texto enviado a ${selected.name}.`;
      return;
    } catch {
      // Fall back to local copy below.
    }
  }
  try {
    await invoke("copy_clipboard_history_item", { text });
    clipboardHistoryStatusEl.textContent = "Texto copiado al portapapeles.";
  } catch (err) {
    clipboardHistoryStatusEl.textContent = `Error al compartir: ${String(err)}`;
  }
}

function openHistoryEditModal(text: string) {
  if (!historyEditModal || !historyEditTextarea) return;
  historyEditTextarea.value = text;
  historyEditModal.classList.remove("hidden");
  setTimeout(() => historyEditTextarea.focus(), 50);
}

if (historyEditModal && historyEditTextarea) {
  historyEditCloseBtn?.addEventListener("click", () => historyEditModal.classList.add("hidden"));
  historyEditModal.addEventListener("click", (e) => {
    if (e.target === historyEditModal) historyEditModal.classList.add("hidden");
  });
  historyEditCopyBtn?.addEventListener("click", async () => {
    try {
      await invoke("copy_clipboard_history_item", { text: historyEditTextarea.value });
      clipboardHistoryStatusEl.textContent = "Texto editado copiado al portapapeles.";
      historyEditModal.classList.add("hidden");
    } catch (err) {
      clipboardHistoryStatusEl.textContent = `Error al copiar: ${String(err)}`;
    }
  });
  historyEditShareBtn?.addEventListener("click", async () => {
    await shareHistoryText(historyEditTextarea.value);
    historyEditModal.classList.add("hidden");
  });
}

let openHistoryMenuEl: HTMLElement | null = null;

function closeOpenHistoryMenu() {
  if (openHistoryMenuEl) {
    openHistoryMenuEl.classList.add("hidden");
    openHistoryMenuEl = null;
  }
}

document.addEventListener("click", (e) => {
  if (!openHistoryMenuEl) return;
  const target = e.target as Node | null;
  if (target && !openHistoryMenuEl.parentElement?.contains(target)) {
    closeOpenHistoryMenu();
  }
});

function renderClipboardHistory() {
  closeOpenHistoryMenu();
  clipboardHistoryListEl.innerHTML = "";
  const total = clipboardHistoryItems.length;
  clipboardHistoryClearBtn.disabled = total === 0;

  if (total === 0) {
    clipboardHistoryListEl.innerHTML = '<li class="muted">Sin textos recibidos todavía.</li>';
    clipboardHistoryPaginationEl.classList.add("hidden");
    return;
  }

  const totalPages = Math.max(1, Math.ceil(total / CLIPBOARD_HISTORY_PAGE_SIZE));
  if (clipboardHistoryPage > totalPages) clipboardHistoryPage = totalPages;
  if (clipboardHistoryPage < 1) clipboardHistoryPage = 1;

  const start = (clipboardHistoryPage - 1) * CLIPBOARD_HISTORY_PAGE_SIZE;
  const pageItems = clipboardHistoryItems.slice(start, start + CLIPBOARD_HISTORY_PAGE_SIZE);

  // Group items by peer name preserving most-recent group order.
  const groups = new Map<string, ClipboardHistoryEntryDto[]>();
  for (const item of pageItems) {
    const key = item.peerName || "Dispositivo";
    const bucket = groups.get(key);
    if (bucket) {
      bucket.push(item);
    } else {
      groups.set(key, [item]);
    }
  }

  for (const [peerName, items] of groups) {
    const header = document.createElement("li");
    header.className = "history-group-header";
    const matchedPeer = trustedPeers.find((p) => p.name === peerName);
    const osHtml = matchedPeer ? osBadgeHtml(matchedPeer.platform, true) : "";
    header.innerHTML = `<strong>${escapeHtml(peerName)}</strong><span class="history-group-count">${items.length}</span>${osHtml}`;
    clipboardHistoryListEl.appendChild(header);

    for (const item of items) {
      const li = document.createElement("li");
      li.className = "list-item history-item-card";

      const content = document.createElement("div");
      content.className = "history-item-content";

      const textEl = document.createElement("span");
      textEl.className = "history-item-text";
      textEl.textContent = item.text;
      content.appendChild(textEl);

      const side = document.createElement("div");
      side.className = "history-item-side";

      const menuBtn = document.createElement("button");
      menuBtn.type = "button";
      menuBtn.className = "btn icon-btn history-menu-btn";
      menuBtn.title = "Acciones";
      menuBtn.setAttribute("aria-label", "Acciones");
      menuBtn.setAttribute("aria-haspopup", "menu");
      menuBtn.innerHTML = `<svg class="icon-svg" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><circle cx="12" cy="5" r="2"></circle><circle cx="12" cy="12" r="2"></circle><circle cx="12" cy="19" r="2"></circle></svg>`;

      const menuPopup = document.createElement("div");
      menuPopup.className = "history-menu-popup hidden";
      menuPopup.setAttribute("role", "menu");

      const editBtn = document.createElement("button");
      editBtn.type = "button";
      editBtn.className = "history-menu-item";
      editBtn.setAttribute("role", "menuitem");
      editBtn.innerHTML = `<svg class="icon-svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 20h9"></path><path d="M16.5 3.5a2.121 2.121 0 0 1 3 3L7 19l-4 1 1-4L16.5 3.5z"></path></svg><span>Editar</span>`;
      editBtn.onclick = (e) => {
        e.stopPropagation();
        closeOpenHistoryMenu();
        openHistoryEditModal(item.text);
      };

      const copyBtn = document.createElement("button");
      copyBtn.type = "button";
      copyBtn.className = "history-menu-item";
      copyBtn.setAttribute("role", "menuitem");
      copyBtn.innerHTML = `<svg class="icon-svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="9" width="13" height="13" rx="2" ry="2"></rect><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"></path></svg><span>Copiar</span>`;
      copyBtn.onclick = async (e) => {
        e.stopPropagation();
        closeOpenHistoryMenu();
        try {
          await invoke("copy_clipboard_history_item", { text: item.text });
          clipboardHistoryStatusEl.textContent = "Texto copiado al portapapeles.";
        } catch (err) {
          clipboardHistoryStatusEl.textContent = `Error al copiar: ${String(err)}`;
        }
      };

      const shareBtn = document.createElement("button");
      shareBtn.type = "button";
      shareBtn.className = "history-menu-item";
      shareBtn.setAttribute("role", "menuitem");
      shareBtn.innerHTML = `<svg class="icon-svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="18" cy="5" r="3"></circle><circle cx="6" cy="12" r="3"></circle><circle cx="18" cy="19" r="3"></circle><line x1="8.59" y1="13.51" x2="15.42" y2="17.49"></line><line x1="15.41" y1="6.51" x2="8.59" y2="10.49"></line></svg><span>Compartir</span>`;
      shareBtn.onclick = (e) => {
        e.stopPropagation();
        closeOpenHistoryMenu();
        void shareHistoryText(item.text);
      };

      menuPopup.append(editBtn, copyBtn, shareBtn);

      menuBtn.onclick = (e) => {
        e.stopPropagation();
        const isSame = openHistoryMenuEl === menuPopup;
        closeOpenHistoryMenu();
        if (!isSame) {
          menuPopup.classList.remove("hidden");
          openHistoryMenuEl = menuPopup;
        }
      };

      const timeEl = document.createElement("span");
      timeEl.className = "history-item-time";
      timeEl.textContent = item.receivedMs > 0
        ? new Date(item.receivedMs).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
        : "";

      side.append(menuBtn, menuPopup, timeEl);
      li.append(content, side);
      clipboardHistoryListEl.appendChild(li);
    }
  }

  clipboardHistoryPageInfoEl.textContent = `Página ${clipboardHistoryPage} / ${totalPages} (${total})`;
  clipboardHistoryPrevBtn.disabled = clipboardHistoryPage <= 1;
  clipboardHistoryNextBtn.disabled = clipboardHistoryPage >= totalPages;
  clipboardHistoryPaginationEl.classList.toggle("hidden", totalPages <= 1);
}

async function refreshClipboardHistory() {
  try {
    clipboardHistoryItems = await invoke<ClipboardHistoryEntryDto[]>("list_clipboard_history");
    renderClipboardHistory();
  } catch {
    // ignore
  }
}

clipboardHistoryPrevBtn.onclick = () => {
  if (clipboardHistoryPage > 1) {
    clipboardHistoryPage -= 1;
    renderClipboardHistory();
  }
};

clipboardHistoryNextBtn.onclick = () => {
  const totalPages = Math.max(1, Math.ceil(clipboardHistoryItems.length / CLIPBOARD_HISTORY_PAGE_SIZE));
  if (clipboardHistoryPage < totalPages) {
    clipboardHistoryPage += 1;
    renderClipboardHistory();
  }
};

clipboardHistoryClearBtn.onclick = async () => {
  try {
    await invoke("clear_clipboard_history");
    clipboardHistoryItems = [];
    clipboardHistoryPage = 1;
    renderClipboardHistory();
    clipboardHistoryStatusEl.textContent = "Historial limpiado.";
  } catch (err) {
    clipboardHistoryStatusEl.textContent = `Error al limpiar historial: ${String(err)}`;
  }
};

  await listen<ClipboardReceivedEvent>("sbridge://clipboard-received", (e) => {
    const preview = e.payload.text.length > 60
      ? `${e.payload.text.slice(0, 60)}...`
      : e.payload.text;
    clipboardStatusEl.textContent = `Recibido de ${e.payload.peerName}: "${preview}"`;
  });

  await listen<NotificationReceivedEvent>("sbridge://notification-received", (e) => {
    notifStatusEl.textContent = `Recibida de ${e.payload.peerName}: ${e.payload.title} — ${e.payload.body}`;
  });

  await listen<{ peerName: string; url: string }>("sbridge://url-opened", (e) => {
    clipboardStatusEl.textContent = `Enlace abierto desde ${e.payload.peerName}: ${e.payload.url}`;
  });

  await listen<MediaControlReceivedEvent>("sbridge://media-control-received", (e) => {
    const act = e.payload.action;
    const label = typeof act === "string"
      ? (MEDIA_ACTION_LABELS[act] ?? act)
      : `Ir a ${formatMediaTime(act.seek.position_ms)}`;
    mediaStatusEl.textContent = `Ejecutado "${label}" desde ${e.payload.peerName}.`;
  });

  await listen<{ peerId: string; status: MediaStatusDto }>("sbridge://remote-media-status", (e) => {
    if (getSelectedPeer()?.id === e.payload.peerId) {
      applyMediaStatus(e.payload.status);
    }
  });

  await listen("sbridge://clipboard-history-updated", () => {
    clipboardHistoryPage = 1;
    void refreshClipboardHistory();
  });

  try {
    const syncStatus = await invoke<ClipboardSyncStatusEvent>("get_clipboard_sync_status");
    applyClipboardSyncStatus(syncStatus);
  } catch {
    // ignore
  }
  void refreshClipboardHistory();

  await listen<UpdateProgressEvent>("sbridge://update-progress", (e) => {
    const { downloadedBytes, totalBytes } = e.payload;
    const mb = (downloadedBytes / (1024 * 1024)).toFixed(1);
    if (totalBytes > 0) {
      const pct = Math.round((downloadedBytes * 100) / totalBytes);
      const totalMb = (totalBytes / (1024 * 1024)).toFixed(1);
      updateProgressBar.style.width = `${pct}%`;
      updateStatusEl.textContent = `Descargando APK... ${pct}% (${mb} / ${totalMb} MB)`;
    } else {
      updateStatusEl.textContent = `Descargando APK... ${mb} MB`;
    }
  });

  void checkPendingSharedFiles();
  if (currentPlatform === "android") {
    void checkForUpdates(true);
  }
  void scanPeers();
  void refreshBatteryOptButton();
  void refreshNotifAccessButton();

  window.addEventListener("focus", () => {
    void checkPendingSharedFiles();
    void refreshBatteryOptButton();
    void refreshNotifAccessButton();
    void reconnectSelectedPeerInForeground();
  });
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") {
      void checkPendingSharedFiles();
      void refreshBatteryOptButton();
      void refreshNotifAccessButton();
      void reconnectSelectedPeerInForeground();
    }
  });
  setInterval(() => {
    if (document.visibilityState === "visible") {
      void reconnectSelectedPeerInForeground();
    }
  }, 6000);

  await listen("sbridge://trusted-updated", () => {
    void refreshTrusted();
  });

  await listen<PeerUnpairedEvent>("sbridge://peer-unpaired", (e) => {
    const msg = `${e.payload.peerName} se ha desvinculado de este dispositivo.`;
    statusTextEl.textContent = msg;
    ctrlStatusEl.textContent = msg;
  });

  await listen<IncomingOfferEvent>("sbridge://offer", (e) => {
    const o = e.payload;
    pendingUnpairPeer = null;
    offerAcceptBtn.textContent = "Aceptar y emparejar";
    activeOfferId = o.offerId;
    offerTitle.textContent = o.isPairOnly
      ? `Emparejar con ${o.peerName}`
      : `Archivos de ${o.peerName}`;
    offerDesc.innerHTML = o.isPairOnly
      ? `<strong>${escapeHtml(o.peerName)}</strong> ${osBadgeHtml(o.peerPlatform)} <span class="pill-badge net-meta">huella ${escapeHtml(o.peerFingerprint)}</span> solicita emparejamiento permanente.`
      : `<strong>${escapeHtml(o.peerName)}</strong> ${osBadgeHtml(o.peerPlatform)} <span class="pill-badge net-meta">huella ${escapeHtml(o.peerFingerprint)}</span> quiere enviar ${o.fileCount} archivo(s) (${formatBytes(o.totalBytes)}).`;
    offerModal.classList.remove("hidden");
  });
}

async function refreshBatteryOptButton() {
  try {
    const ignoring = await invoke<boolean>("get_battery_optimization_status");
    if (ignoring) {
      batteryOptBtn.classList.add("hidden");
    } else {
      batteryOptBtn.classList.remove("hidden");
    }
  } catch {
    batteryOptBtn.classList.add("hidden");
  }
}

batteryOptBtn.onclick = async () => {
  try {
    await invoke("request_battery_optimization_exemption");
  } catch {
    // ignore
  }
};

async function refreshNotifAccessButton() {
  try {
    const enabled = await invoke<boolean>("get_notification_listener_status");
    notifAccessBtn.classList.toggle("hidden", enabled);
  } catch {
    notifAccessBtn.classList.add("hidden");
  }
}

notifAccessBtn.onclick = async () => {
  try {
    await invoke("request_notification_listener_access");
  } catch {
    // ignore
  }
};

if (notifSettingsBtn) {
  if (/android/i.test(navigator.userAgent)) {
    notifSettingsBtn.classList.remove("hidden");
  }
  notifSettingsBtn.onclick = async () => {
    try {
      await invoke("open_notification_settings");
    } catch {
      // ignore
    }
  };
}

function applyAutostartButton(enabled: boolean) {
  autostartEnabled = enabled;
  autostartBtn.classList.remove("hidden");
  autostartBtn.textContent = enabled ? "Inicio auto: ON" : "Inicio auto: OFF";
  autostartBtn.classList.toggle("primary", enabled);
}

async function refreshAutostartButton() {
  try {
    const enabled = await invoke<boolean>("get_autostart_status");
    applyAutostartButton(enabled);
  } catch {
    autostartBtn.classList.add("hidden");
  }
}

autostartBtn.onclick = async () => {
  autostartBtn.disabled = true;
  try {
    const next = await invoke<boolean>("set_autostart_enabled", { enabled: !autostartEnabled });
    applyAutostartButton(next);
  } catch {
    // ignore
  } finally {
    autostartBtn.disabled = false;
  }
};

// Disable zoom gestures and keyboard/wheel zoom shortcuts across desktop & mobile WebViews.
window.addEventListener(
  "wheel",
  (e) => {
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
    }
  },
  { passive: false }
);
window.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && ["+", "-", "=", "_", "0"].includes(e.key)) {
    e.preventDefault();
  }
});
document.addEventListener("gesturestart", (e) => e.preventDefault());

function initMobileTabs() {
  const buttons = Array.from(document.querySelectorAll<HTMLButtonElement>(".mobile-tab-btn"));
  if (buttons.length === 0) return;

  const setActiveTab = (tab: string) => {
    document.body.dataset.activeTab = tab;
    for (const btn of buttons) {
      const isActive = btn.dataset.tabTarget === tab;
      btn.classList.toggle("active", isActive);
      btn.setAttribute("aria-selected", isActive ? "true" : "false");
    }
    window.scrollTo(0, 0);
  };

  for (const btn of buttons) {
    btn.onclick = () => {
      const tab = btn.dataset.tabTarget;
      if (tab) setActiveTab(tab);
    };
  }

  if (!document.body.dataset.activeTab) {
    setActiveTab("control");
  }
}

initMobileTabs();
void init();
