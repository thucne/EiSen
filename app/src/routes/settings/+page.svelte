<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { listen } from "@tauri-apps/api/event";
  import { disable, enable } from "@tauri-apps/plugin-autostart";
  import { open } from "@tauri-apps/plugin-dialog";
  import * as api from "$lib/api";
  import logoMark from "$lib/assets/eisen-mark-reversed.svg";
  import Toast from "$lib/components/Toast.svelte";
  import { isWindowsUserAgent, normalizeHotkey, supportedHotkeys } from "$lib/hotkeyOptions";
  import { i18n, initLang, setLang, uiLangFromConfig } from "$lib/i18n";
  import {
    ArrowLeft,
    Check,
    Folder,
    Globe,
    Globe2,
    Keyboard,
    Power,
    RotateCcw,
    Settings,
    PenLine,
    Clock,
    RefreshCw,
    Volume2, GalleryThumbnails,
  } from "@lucide/svelte";

  const t = $derived($i18n);

  let cfg = $state<api.AppConfig | null>(null);
  let appVersion = $state<string>("");
  let isWindows = $state(false);
  let updaterStatus = $state<api.UpdaterStatus | null>(null);
  let toast = $state<{
    message: string;
    kind: "ok" | "err";
    sticky: boolean;
  } | null>(null);
  let confirmedCfg: api.AppConfig | null = null;
  let configRevision = 0;
  let configQueue: Promise<void> = Promise.resolve();

  function showToast(message: string, kind: "ok" | "err", sticky = false) {
    toast = { message, kind, sticky };
  }

  const hotkeyOptions = $derived(supportedHotkeys(isWindows, cfg?.hotkey));
  const LANGS: api.Lang[] = ["En", "Vi"];

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      void goto("/");
    }
  }

  onMount(() => {
    isWindows = isWindowsUserAgent(navigator.userAgent);
    void initLang();
    api.getAppVersion().then((v) => { if (v) appVersion = v; }).catch(() => {});
    api.getUpdaterStatus().then((s) => { if (s) updaterStatus = s; }).catch(() => {});
    let disposed = false;
    let unUpdateStatus: (() => void) | undefined;
    void listen<api.UpdaterStatus>("update-status", (e) => {
      updaterStatus = e.payload;
    })
      .then((unlisten) => {
        if (disposed) unlisten();
        else unUpdateStatus = unlisten;
      })
      .catch(() => {});
    void load();
    return () => {
      disposed = true;
      unUpdateStatus?.();
    };
  });

  async function load() {
    try {
      const loaded = await api.getConfig();
      confirmedCfg = loaded;
      const hotkey = normalizeHotkey(isWindows, loaded.hotkey);
      cfg = hotkey === loaded.hotkey ? loaded : { ...loaded, hotkey };
      setLang(uiLangFromConfig(cfg.lang));
      if (hotkey !== loaded.hotkey) {
        try {
          const persisted = await api.setConfig(cfg);
          cfg = persisted ?? cfg;
        } catch (err) {
          showToast(String(err), "err", true);
        }
      }
    } catch (err) {
      showToast(String(err), "err", true);
    }
  }

  function enqueueConfig<T>(operation: () => Promise<T>): Promise<T> {
    const pending = configQueue.then(operation, operation);
    configQueue = pending.then(() => undefined, () => undefined);
    return pending;
  }

  function configPatch(previous: api.AppConfig, next: api.AppConfig): Partial<api.AppConfig> {
    const patch: Partial<api.AppConfig> = {};
    if (previous.filename_template !== next.filename_template) patch.filename_template = next.filename_template;
    if (previous.lang !== next.lang) patch.lang = next.lang;
    if (previous.save_dir !== next.save_dir) patch.save_dir = next.save_dir;
    if (previous.launch_at_login !== next.launch_at_login) patch.launch_at_login = next.launch_at_login;
    if (previous.hotkey !== next.hotkey) patch.hotkey = next.hotkey;
    if (previous.play_sounds !== next.play_sounds) patch.play_sounds = next.play_sounds;
    if (previous.show_thumbnail !== next.show_thumbnail) patch.show_thumbnail = next.show_thumbnail;
    if (previous.thumbnail_duration !== next.thumbnail_duration) {
      patch.thumbnail_duration = next.thumbnail_duration;
    }
    if (previous.pen_smoothing !== next.pen_smoothing) patch.pen_smoothing = next.pen_smoothing;
    if (previous.auto_check_updates !== next.auto_check_updates) {
      patch.auto_check_updates = next.auto_check_updates;
    }
    return patch;
  }

  function setLaunchAtLogin(enabled: boolean): Promise<void> {
    return enabled ? enable() : disable();
  }

  async function save(next: api.AppConfig, reconcileLaunchAtLogin = false) {
    const previous = cfg;
    if (!previous) return;
    const patch = configPatch(previous, next);
    const revision = ++configRevision;
    cfg = next;
    try {
      const persisted = await enqueueConfig(async () => {
        const baseline = confirmedCfg ?? previous;
        const target = { ...baseline, ...patch };
        const reconcileLaunch =
          reconcileLaunchAtLogin || patch.launch_at_login !== undefined;
        try {
          if (reconcileLaunch) await setLaunchAtLogin(target.launch_at_login);
          const result = await api.setConfig(target);
          confirmedCfg = result ?? target;
          return confirmedCfg;
        } catch (error) {
          if (reconcileLaunch) {
            try {
              await setLaunchAtLogin(baseline.launch_at_login);
            } catch (rollbackError) {
              throw new Error(
                `${String(error)}; failed to restore launch-at-login: ${String(rollbackError)}`,
              );
            }
          }
          throw error;
        }
      });
      if (revision === configRevision) {
        cfg = persisted;
        setLang(uiLangFromConfig(persisted.lang));
        showToast(t.settings.saved, "ok");
      }
    } catch (err) {
      if (revision === configRevision) {
        cfg = confirmedCfg ?? previous;
        setLang(uiLangFromConfig(cfg.lang));
      }
      showToast(String(err), "err", true);
    }
  }

  async function onLangChange(e: Event) {
    const value = (e.target as HTMLSelectElement).value as api.Lang;
    if (!cfg || (value !== "En" && value !== "Vi")) return;
    setLang(uiLangFromConfig(value));
    await save({ ...cfg, lang: value });
  }

  async function onHotkeyChange(e: Event) {
    if (!cfg) return;
    const hotkey = (e.target as HTMLSelectElement).value as api.HotkeyPreset;
    await save({ ...cfg, hotkey });
  }

  async function onChooseDir() {
    if (!cfg) return;
    try {
      const dir = await open({ directory: true, multiple: false });
      if (dir && typeof dir === "string") {
        await save({ ...cfg, save_dir: dir });
      }
    } catch (err) {
      showToast(String(err), "err", true);
    }
  }

  async function onLaunchToggle(e: Event) {
    if (!cfg) return;
    const on = (e.target as HTMLInputElement).checked;
    await save({ ...cfg, launch_at_login: on }, true);
  }

  async function onPlaySoundsToggle(e: Event) {
    if (!cfg) return;
    const on = (e.target as HTMLInputElement).checked;
    await save({ ...cfg, play_sounds: on });
  }

  async function onShowThumbnailToggle(e: Event) {
    if (!cfg) return;
    const on = (e.target as HTMLInputElement).checked;
    await save({ ...cfg, show_thumbnail: on });
  }

  async function onThumbnailDurationChange(e: Event) {
    if (!cfg) return;
    const value = parseFloat((e.target as HTMLSelectElement).value);
    await save({ ...cfg, thumbnail_duration: value });
  }

  async function onPenSmoothingChange(e: Event) {
    if (!cfg) return;
    const value = (e.target as HTMLSelectElement).value as api.PenSmoothing;
    await save({ ...cfg, pen_smoothing: value });
  }

  async function onAutoCheckUpdatesToggle(e: Event) {
    if (!cfg) return;
    const on = (e.target as HTMLInputElement).checked;
    await save({ ...cfg, auto_check_updates: on });
  }

  async function onCheckForUpdates() {
    try {
      const next = await api.checkForUpdate();
      updaterStatus = next;
      if (next.state === "up_to_date") {
        showToast(t.updates.upToDate, "ok");
      } else if (next.state === "error" && next.error) {
        showToast(`${t.updates.checkFailed}: ${next.error}`, "err", true);
      }
    } catch (err) {
      showToast(`${t.updates.checkFailed}: ${String(err)}`, "err", true);
    }
  }

  async function onInstallUpdate() {
    try {
      await api.installUpdate();
    } catch (err) {
      showToast(`${t.updates.installFailed}: ${String(err)}`, "err", true);
    }
  }

  const updateSummary = $derived.by(() => {
    if (!updaterStatus) return t.updates.autoCheckHelp;
    switch (updaterStatus.state) {
      case "checking":
        return t.updates.checking;
      case "up_to_date":
        return t.updates.upToDate;
      case "available":
        return updaterStatus.update
          ? t.updates.available.replace("{version}", `v${updaterStatus.update.version}`)
          : t.updates.autoCheckHelp;
      case "downloading": {
        const pct = Math.round((updaterStatus.progress ?? 0) * 100);
        return t.updates.downloading.replace("{pct}", String(pct));
      }
      case "installing":
        return t.updates.installing;
      case "error":
        return updaterStatus.error
          ? `${t.updates.checkFailed}: ${updaterStatus.error}`
          : t.updates.checkFailed;
      default:
        return t.updates.autoCheckHelp;
    }
  });

  async function onReset() {
    if (!cfg) return;
    const previous = cfg;
    const revision = ++configRevision;
    try {
      const reset = await enqueueConfig(async () => {
        const baseline = confirmedCfg ?? previous;
        try {
          await disable();
          const result = await api.resetConfig();
          confirmedCfg = result;
          return result;
        } catch (error) {
          try {
            await setLaunchAtLogin(baseline.launch_at_login);
          } catch (rollbackError) {
            throw new Error(
              `${String(error)}; failed to restore launch-at-login: ${String(rollbackError)}`,
            );
          }
          throw error;
        }
      });
      if (revision === configRevision) {
        cfg = reset;
        setLang(uiLangFromConfig(reset.lang));
        showToast(t.settings.resetDone, "ok");
      }
    } catch (err) {
      if (revision === configRevision) {
        cfg = confirmedCfg ?? previous;
        setLang(uiLangFromConfig(cfg.lang));
      }
      showToast(String(err), "err", true);
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<main class="settings-container animate-fade">
  <header class="settings-header">
    <button class="back-btn" onclick={() => void goto("/")}>
      <ArrowLeft size={16} />
      <span>{t.actions.back}</span>
    </button>
    <div class="header-brand">
      <img src={logoMark} alt="EiSen Logo" class="settings-logo" />
      <h1 class="header-title">EiSen — {t.settings.title}</h1>
    </div>
  </header>

  {#if cfg}
    <div class="settings-card animate-slide">
      <!-- Language -->
      <div class="setting-row">
        <div class="row-label">
          <Globe2 size={18} class="row-icon" />
          <div>
            <h3>{t.settings.language}</h3>
            <p>{t.settings.languageHelp}</p>
          </div>
        </div>
        <select class="custom-select" value={cfg.lang} onchange={onLangChange}>
          {#each LANGS as l (l)}
            <option value={l}>{t.langNames[l === "En" ? "en" : "vi"]}</option>
          {/each}
        </select>
      </div>

      <!-- Hotkey -->
      <div class="setting-row">
        <div class="row-label">
          <Keyboard size={18} class="row-icon" />
          <div>
            <h3>{t.settings.hotkey}</h3>
            <p>{t.settings.hotkeyHelp}</p>
          </div>
        </div>
        <select class="custom-select" value={cfg.hotkey} onchange={onHotkeyChange}>
          {#each hotkeyOptions as h (h)}
            <option value={h}>{t.hotkeyNames[h]}</option>
          {/each}
        </select>
      </div>

      <!-- Output Directory -->
      <div class="setting-row">
        <div class="row-label">
          <Folder size={18} class="row-icon" />
          <div>
            <h3>{t.settings.saveDir}</h3>
            <p class="dir-path" title={cfg.save_dir}>{cfg.save_dir}</p>
          </div>
        </div>
        <button class="btn-secondary" onclick={onChooseDir}>
          {t.settings.choose}
        </button>
      </div>

      <div class="setting-row">
        <label class="row-label" for="filename">
          <PenLine size={18} class="row-icon" />
          <span>{t.settings.filename}</span>
        </label>
        <input class="custom-select" id="filename" maxlength="60" spellcheck="false"
          placeholder={'EiSen_{date}_{time}'} value={cfg.filename_template ?? ""}
          onchange={(e) => cfg && save({ ...cfg, filename_template: e.currentTarget.value })} />
      </div>

      <!-- Launch at login -->
      <div class="setting-row">
        <div class="row-label">
          <Power size={18} class="row-icon" />
          <div>
            <h3>{t.settings.launchAtLogin}</h3>
            <p>{t.settings.launchHelp}</p>
          </div>
        </div>
        <label class="toggle-switch">
          <input type="checkbox" aria-label={t.settings.launchAtLogin} checked={cfg.launch_at_login} onchange={onLaunchToggle} />
          <span class="slider"></span>
        </label>
      </div>

      <!-- Sound effects -->
      <div class="setting-row">
        <div class="row-label">
          <Volume2 size={18} class="row-icon" />
          <div>
            <h3>{t.settings.playSounds}</h3>
            <p>{t.settings.playSoundsHelp}</p>
          </div>
        </div>
        <label class="toggle-switch">
          <input type="checkbox" aria-label={t.settings.playSounds} checked={cfg.play_sounds} onchange={onPlaySoundsToggle} />
          <span class="slider"></span>
        </label>
      </div>

      {#if !isWindows}
        <div class="setting-row">
          <div class="row-label">
            <GalleryThumbnails size={18} class="row-icon" />
            <div>
              <h3>{t.settings.showThumbnail}</h3>
              <p>{t.settings.showThumbnailHelp}</p>
            </div>
          </div>
          <label class="toggle-switch">
            <input type="checkbox" aria-label={t.settings.showThumbnail} checked={cfg.show_thumbnail} onchange={onShowThumbnailToggle} />
            <span class="slider"></span>
          </label>
        </div>

        {#if cfg.show_thumbnail}
          <div class="setting-row">
            <div class="row-label">
              <Clock size={18} class="row-icon" />
              <div>
                <h3>{t.settings.thumbnailDuration}</h3>
                <p>{t.settings.thumbnailDurationHelp}</p>
              </div>
            </div>
            <select
              class="custom-select"
              aria-label={t.settings.thumbnailDuration}
              value={String(cfg.thumbnail_duration ?? 1.5)}
              onchange={onThumbnailDurationChange}
            >
              <option value="1.5">{t.settings.thumbnailDuration15}</option>
              <option value="3">{t.settings.thumbnailDuration3}</option>
              <option value="5">{t.settings.thumbnailDuration5}</option>
              <option value="8">{t.settings.thumbnailDuration8}</option>
            </select>
          </div>
        {/if}
      {/if}

      <!-- Pen smoothing -->
      <div class="setting-row">
        <div class="row-label">
          <PenLine size={18} class="row-icon" />
          <div>
            <h3>{t.settings.penSmoothing}</h3>
            <p>{t.settings.penSmoothingHelp}</p>
          </div>
        </div>
        <select class="custom-select" aria-label={t.settings.penSmoothing} value={cfg.pen_smoothing} onchange={onPenSmoothingChange}>
          <option value="Off">{t.settings.penSmoothingOff}</option>
          <option value="Medium">{t.settings.penSmoothingMedium}</option>
          <option value="High">{t.settings.penSmoothingHigh}</option>
        </select>
      </div>

      <!-- Updates (direct DMG / NSIS installs only; absent in Microsoft Store MSIX) -->
      {#if updaterStatus?.supported}
        <div class="setting-row">
          <div class="row-label">
            <RefreshCw size={18} class="row-icon" />
            <div>
              <h3>{t.updates.autoCheck}</h3>
              <p>{updateSummary}</p>
            </div>
          </div>
          <div class="row-controls">
            {#if (updaterStatus.state === "available" || updaterStatus.state === "downloading" || updaterStatus.state === "installing") && updaterStatus.update}
              <button
                class="btn-primary-sm"
                disabled={updaterStatus.state === "downloading" || updaterStatus.state === "installing"}
                onclick={onInstallUpdate}
              >
                {t.updates.installNow}
              </button>
            {:else}
              <button
                class="btn-secondary"
                disabled={updaterStatus.state === "checking"}
                onclick={onCheckForUpdates}
              >
                {updaterStatus.state === "checking" ? t.updates.checking : t.updates.checkNow}
              </button>
            {/if}
            <label class="toggle-switch">
              <input
                type="checkbox"
                aria-label={t.updates.autoCheck}
                checked={cfg.auto_check_updates ?? true}
                onchange={onAutoCheckUpdatesToggle}
              />
              <span class="slider"></span>
            </label>
          </div>
        </div>
      {/if}

      <!-- Reset defaults -->
      <div class="setting-row">
        <div class="row-label">
          <RotateCcw size={18} class="row-icon danger" />
          <div>
            <h3>{t.settings.resetTitle}</h3>
            <p>{t.settings.resetHelp}</p>
          </div>
        </div>
        <button class="btn-danger" onclick={onReset}>
          {t.settings.resetDefaults}
        </button>
      </div>

      <!-- Version & System Info -->
      <div class="setting-row no-border">
        <div class="row-label">
          <Settings size={18} class="row-icon" />
          <div>
            <h3>{t.settings.version}</h3>
            <p class="version-sub">EiSen v{appVersion} • macOS &amp; Windows</p>
          </div>
        </div>
        <span class="version-tag">v{appVersion}</span>
      </div>
    </div>
  {:else}
    <p class="loading-state">{t.settings.loading}</p>
  {/if}

  {#if toast}
    <Toast
      message={toast.message}
      kind={toast.kind}
      duration={toast.sticky ? null : undefined}
      onexpire={() => (toast = null)}
    />
  {/if}
</main>

<style>
  :global(html),
  :global(body) {
    margin: 0;
    padding: 0;
    background: transparent;
    color: #f8fafc;
    overflow-y: auto;
  }

  .settings-container {
    max-width: 680px;
    margin: 0 auto;
    padding: 36px 24px;
  }

  .settings-header {
    display: flex;
    align-items: center;
    gap: 16px;
    margin-bottom: 24px;
  }

  .header-brand {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .settings-logo {
    width: 24px;
    height: 24px;
    border-radius: 6px;
    object-fit: contain;
    filter: drop-shadow(0 4px 10px rgba(0, 0, 0, 0.4));
  }

  .back-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 32px;
    padding: 0 12px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.06);
    border: 1px solid rgba(255, 255, 255, 0.1);
    color: #cbd5e1;
    font-size: 13px;
    font-weight: 500;
  }

  .back-btn:hover {
    background: rgba(255, 255, 255, 0.12);
    color: #ffffff;
  }

  .header-title {
    font-size: 18px;
    font-weight: 700;
    margin: 0;
  }

  .settings-card {
    border-radius: 16px;
    background: rgba(22, 24, 34, 0.75);
    border: 1px solid rgba(255, 255, 255, 0.08);
    box-shadow: 0 12px 28px rgba(0, 0, 0, 0.3);
    padding: 8px 20px;
  }

  .setting-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 18px 0;
    border-bottom: 1px solid rgba(255, 255, 255, 0.06);
  }
  .setting-row.no-border {
    border-bottom: none;
  }

  .row-label {
    display: flex;
    align-items: center;
    gap: 14px;
    flex: 1;
    padding-right: 16px;
  }

  :global(.row-icon) {
    color: var(--accent-primary, #6366f1);
    flex-shrink: 0;
  }
  :global(.row-icon.danger) {
    color: #ef4444;
  }

  .row-label h3 {
    margin: 0;
    font-size: 14px;
    font-weight: 600;
  }

  .row-label p {
    margin: 3px 0 0;
    font-size: 12px;
    color: #94a3b8;
  }

  .dir-path {
    font-family: var(--font-mono, monospace);
    font-size: 11px !important;
    word-break: break-all;
  }

  .custom-select {
    font-family: var(--font-sans), system-ui, sans-serif;
    font-size: 13px;
    padding: 8px 12px;
    border-radius: 8px;
    background: rgba(15, 16, 21, 0.9);
    border: 1px solid rgba(255, 255, 255, 0.12);
    color: #f8fafc;
    outline: none;
    cursor: pointer;
  }

  .btn-secondary {
    display: inline-flex;
    align-items: center;
    height: 34px;
    padding: 0 14px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.08);
    border: 1px solid rgba(255, 255, 255, 0.12);
    color: #f8fafc;
    font-size: 13px;
    font-weight: 500;
  }

  .btn-secondary:hover {
    background: rgba(255, 255, 255, 0.15);
  }

  .row-controls {
    display: inline-flex;
    align-items: center;
    gap: 12px;
    flex-shrink: 0;
  }

  .btn-primary-sm {
    display: inline-flex;
    align-items: center;
    height: 34px;
    padding: 0 14px;
    border-radius: 8px;
    background: var(--accent-gradient, linear-gradient(135deg, #6366f1, #a855f7));
    color: #ffffff;
    font-size: 13px;
    font-weight: 600;
  }

  .btn-primary-sm:disabled,
  .btn-secondary:disabled {
    opacity: 0.55;
    cursor: default;
  }

  .btn-danger {
    display: inline-flex;
    align-items: center;
    height: 34px;
    padding: 0 14px;
    border-radius: 8px;
    background: rgba(239, 68, 68, 0.15);
    border: 1px solid rgba(239, 68, 68, 0.3);
    color: #fca5a5;
    font-size: 13px;
    font-weight: 500;
  }

  .btn-danger:hover {
    background: rgba(239, 68, 68, 0.25);
  }

  /* Toggle Switch */
  .toggle-switch {
    position: relative;
    display: inline-block;
    width: 44px;
    height: 24px;
  }

  .toggle-switch input {
    opacity: 0;
    width: 0;
    height: 0;
  }

  .slider {
    position: absolute;
    cursor: pointer;
    inset: 0;
    background-color: rgba(255, 255, 255, 0.15);
    transition: 0.2s;
    border-radius: 24px;
  }

  .slider:before {
    position: absolute;
    content: "";
    height: 18px;
    width: 18px;
    left: 3px;
    bottom: 3px;
    background-color: white;
    transition: 0.2s;
    border-radius: 50%;
  }

  input:checked + .slider {
    background: var(--accent-primary, #6366f1);
  }

  input:checked + .slider:before {
    transform: translateX(20px);
  }

  .version-tag {
    font-size: 11px;
    font-weight: 600;
    font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    padding: 3px 8px;
    border-radius: 6px;
    background: rgba(99, 102, 241, 0.15);
    color: #a5b4fc;
    border: 1px solid rgba(99, 102, 241, 0.3);
  }

  .version-sub {
    font-size: 12px;
    color: #94a3b8;
    margin: 2px 0 0;
  }
</style>
