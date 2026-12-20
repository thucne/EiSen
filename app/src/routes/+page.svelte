<script lang="ts">
  import { onMount, tick } from "svelte";
  import { goto } from "$app/navigation";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import * as api from "$lib/api";
  import logoMark from "$lib/assets/eisen-mark-reversed.svg";
  import LibraryPanel from "$lib/library/LibraryPanel.svelte";
  import { libraryLabels } from "$lib/library/labels";
  import { i18n, initLang, lang } from "$lib/i18n";
  import Toast from "$lib/components/Toast.svelte";
  import {
    Camera,
    Keyboard,
    RefreshCw,
    Settings,
    Timer,
  } from "@lucide/svelte";

  const t = $derived($i18n);

  let status = $state<string | null>(null);
  let cfg = $state<api.AppConfig | null>(null);
  const l = $derived(libraryLabels[$lang]);
  let timerOpen = $state(false);
  let timerControl: HTMLDivElement;
  let timerButton: HTMLButtonElement;

  function dismissOutsideTimer(event: Event) {
    if (timerOpen && event.target instanceof Node && !timerControl.contains(event.target)) timerOpen = false;
  }

  async function timerKeys(event: KeyboardEvent) {
    // A pointer click in WebKit does not necessarily focus the timer button.
    if (!timerOpen && event.target !== timerButton) return;
    if (event.key === "Escape" && timerOpen) {
      event.preventDefault();
      timerOpen = false;
      timerButton.focus();
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      timerOpen = true;
      await tick();
      const choices = Array.from(timerControl.querySelectorAll<HTMLButtonElement>(".timer-options button"));
      const index = choices.findIndex((item) => item === document.activeElement);
      const next = event.key === "ArrowDown" ? index + 1 : (index <= 0 ? choices.length - 1 : index - 1);
      if (choices.length) choices[next % choices.length].focus();
    }
  }
  let toast = $state<{
    message: string;
    kind: "ok" | "err";
    sticky?: boolean;
  } | null>(null);
  let permissionOk = $state(true);
  let appVersion = $state<string | null>(null);
  let updaterStatus = $state<api.UpdaterStatus | null>(null);
  let dismissedUpdateVersion = $state<string | null>(null);

  function probePermission() {
    api.screenPermission()
      .then((ok) => {
        if (typeof ok === "boolean") permissionOk = ok;
      })
      .catch(() => {});
  }

  onMount(() => {
    void initLang();
    api.getConfig().then((c) => (cfg = c)).catch(() => {});
    api.getAppVersion().then((v) => { if (v) appVersion = v; }).catch(() => {});
    api.getUpdaterStatus().then((s) => { if (s) updaterStatus = s; }).catch(() => {});
    probePermission();
    const showHotkeyError = (detail: string) => {
      toast = {
        message: `${t.settings.hotkeyUnavailable}: ${detail}`,
        kind: "err",
        sticky: true,
      };
    };
    const showHotkeyWarning = (detail: string) => {
      toast = {
        message: detail,
        kind: "ok",
        sticky: true,
      };
    };
    void invoke<string | null>("cmd_hotkey_error").then((msg) => {
      if (msg) showHotkeyError(msg);
    });
    void invoke<string | null>("cmd_hotkey_warning").then((msg) => {
      if (msg) showHotkeyWarning(msg);
    });
    const unHotkey = listen<string>("hotkey-error", (e) => {
      showHotkeyError(e.payload);
    });
    const unHotkeyWarning = listen<string>("hotkey-warning", (e) => {
      showHotkeyWarning(e.payload);
    });
    const unS = listen("settings", () => {
      void goto("/settings");
    });
    const unUpdateStatus = listen<api.UpdaterStatus>("update-status", (e) => {
      updaterStatus = e.payload;
      if (e.payload.state === "available" && e.payload.update) {
        if (dismissedUpdateVersion && dismissedUpdateVersion !== e.payload.update.version) {
          dismissedUpdateVersion = null;
        }
      }
    });
    const unCheckUpdates = listen("check-updates", () => {
      void handleManualUpdateCheck();
    });
    return () => {
      void unS.then((fn) => fn());
      void unHotkey.then((fn) => fn());
      void unHotkeyWarning.then((fn) => fn());
      void unUpdateStatus.then((fn) => fn());
      void unCheckUpdates.then((fn) => fn());
    };
  });

  async function handleManualUpdateCheck() {
    try {
      dismissedUpdateVersion = null;
      const next = await api.checkForUpdate();
      updaterStatus = next;
      if (next.state === "up_to_date") {
        showToast(t.updates.upToDate, "ok");
      } else if (next.state === "error" && next.error) {
        showToast(`${t.updates.checkFailed}: ${next.error}`, "err");
      }
    } catch (err) {
      showToast(`${t.updates.checkFailed}: ${String(err)}`, "err");
    }
  }

  async function installAvailableUpdate() {
    try {
      await api.installUpdate();
    } catch (err) {
      showToast(`${t.updates.installFailed}: ${String(err)}`, "err");
    }
  }

  function showToast(message: string, kind: "ok" | "err") {
    toast = { message, kind };
  }

  function captureNow() {
    invoke("cmd_begin_capture").catch((err) => {
      status = String(err);
    });
  }

  async function captureAfter(seconds: number) {
    timerOpen = false;
    try {
      await invoke("cmd_capture_after", { seconds });
    } catch (error) {
      showToast(String(error), "err");
    }
  }
</script>

<svelte:window onfocus={probePermission} onblur={() => timerOpen = false}
  onpointerdowncapture={dismissOutsideTimer} onfocusin={dismissOutsideTimer} onkeydown={timerKeys} />

<main class="hub-container animate-fade">
  {#if !permissionOk}
    <div class="permission-banner" role="alert">
      <h2 class="permission-title">{t.permission.title}</h2>
      <p class="permission-body">{t.permission.body}</p>
      <button class="btn-primary" type="button" onclick={() => void api.openScreenSettings()}>
        {t.permission.cta}
      </button>
      <p class="permission-after">{t.permission.afterGrant}</p>
    </div>
  {/if}
  {#if updaterStatus?.supported &&
    updaterStatus.update &&
    dismissedUpdateVersion !== updaterStatus.update.version &&
    (updaterStatus.state === "available" ||
      updaterStatus.state === "downloading" ||
      updaterStatus.state === "installing")}
    <div class="update-banner animate-slide" role="status">
      <div class="banner-content">
        <RefreshCw size={20} class="banner-icon" />
        <div>
          <h3>{t.updates.bannerTitle.replace("{version}", `v${updaterStatus.update.version}`)}</h3>
          <p>
            {#if updaterStatus.state === "downloading"}
              {t.updates.downloading.replace("{pct}", String(Math.round((updaterStatus.progress ?? 0) * 100)))}
            {:else if updaterStatus.state === "installing"}
              {t.updates.installing}
            {:else}
              {t.updates.bannerBody}
            {/if}
          </p>
        </div>
      </div>
      <div class="update-banner-actions">
        {#if updaterStatus.state === "available"}
          <button
            class="btn-secondary"
            type="button"
            onclick={() => { dismissedUpdateVersion = updaterStatus?.update?.version ?? null; }}
          >
            {t.updates.later}
          </button>
        {/if}
        <button
          class="btn-primary"
          type="button"
          disabled={updaterStatus.state === "downloading" || updaterStatus.state === "installing"}
          onclick={installAvailableUpdate}
        >
          {t.updates.installNow}
        </button>
      </div>
    </div>
  {/if}
  <!-- Top Navigation Bar -->
  <header class="hub-header">
    <div class="brand">
      <img src={logoMark} alt="EiSen Logo" class="hub-logo" />
      <div>
        <div class="brand-title-row">
          <h1 class="brand-title">EiSen</h1>
          {#if appVersion}
            <span class="version-badge">v{appVersion}</span>
          {/if}
        </div>
        <p class="brand-sub">{t.hub.tagline}</p>
      </div>
    </div>

    <div class="header-actions">
      <button class="btn-primary" onclick={captureNow}>
        <Camera size={16} />
        <span>{t.settings.captureNow}</span>
      </button>
      <div class="timer-control" bind:this={timerControl}>
        <button class="btn-secondary timer-button" bind:this={timerButton} type="button"
          title={l.captureTimer} aria-label={l.captureTimer} aria-expanded={timerOpen}
          aria-controls={timerOpen ? "timer-options" : undefined} onclick={() => { timerOpen = !timerOpen; timerButton.focus(); }}>
          <Timer size={16} />
        </button>
        {#if timerOpen}
          <div class="timer-options" id="timer-options" role="group" aria-label={l.captureTimer}>
            {#each [3, 5, 10] as seconds (seconds)}
              <button type="button" onclick={() => void captureAfter(seconds)}>
                {l.seconds.replace("{n}", String(seconds))}
              </button>
            {/each}
          </div>
        {/if}
      </div>
      <button class="btn-secondary" onclick={() => void goto("/settings")}>
        <Settings size={16} />
        <span>{t.settings.openSettings}</span>
      </button>
    </div>
  </header>

  <!-- Quick Shortcut Banner -->
  <section class="shortcut-banner animate-slide">
    <div class="banner-content">
      <Keyboard size={17} />
      <div>
        <h3>{t.settings.hotkey}</h3>
      </div>
    </div>
    <div class="shortcut-badge">
      {#if cfg}
        <span>{t.hotkeyNames[cfg.hotkey]}</span>
      {:else}
        <span>{t.hub.shortcutFallback}</span>
      {/if}
    </div>
  </section>

  <LibraryPanel
    copied={() => showToast(t.toasts.copied, "ok")}
    fail={(message) => showToast(message, "err")}
  />
  {#if status}<div class="status-alert" role="alert">{status}</div>{/if}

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

  :global(body):has(.hub-container) {
    scrollbar-gutter: stable;
    min-height: 100vh;
    background: rgba(15, 16, 21, 0.93);
  }

  .hub-container {
    max-width: 860px;
    margin: 0 auto;
    padding: 24px;
  }

  .permission-banner {
    margin-bottom: 20px;
    padding: 16px 18px;
    border-radius: var(--radius-md);
    border: 1px solid var(--warning);
    background: var(--bg-card);
    color: var(--text-main);
  }

  .permission-title {
    margin: 0;
    font-size: 15px;
    font-weight: 700;
  }

  .permission-body,
  .permission-after {
    margin: 8px 0 0;
    font-size: 13px;
    color: var(--text-muted);
  }

  .permission-banner .btn-primary {
    margin-top: 12px;
  }

  .update-banner {
    margin-bottom: 20px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 16px 20px;
    border-radius: 14px;
    background: rgba(99, 102, 241, 0.12);
    border: 1px solid rgba(99, 102, 241, 0.35);
    color: #f8fafc;
  }

  .update-banner h3 {
    margin: 0;
    font-size: 14px;
    font-weight: 600;
  }

  .update-banner p {
    margin: 4px 0 0;
    font-size: 12.5px;
    color: #cbd5e1;
  }

  .update-banner-actions {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .update-banner .btn-primary:disabled {
    opacity: 0.6;
    cursor: default;
  }

  .hub-header {
    position: relative;
    z-index: 5;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 14px;
  }

  .hub-logo {
    width: 44px;
    height: 44px;
    border-radius: 10px;
    object-fit: contain;
    filter: drop-shadow(0 8px 18px rgba(0, 0, 0, 0.5));
  }

  .brand-title-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .brand-title {
    font-size: 22px;
    font-weight: 700;
    margin: 0;
    letter-spacing: -0.02em;
  }

  .version-badge {
    font-size: 11px;
    font-weight: 600;
    font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    padding: 2px 7px;
    border-radius: 6px;
    background: rgba(99, 102, 241, 0.15);
    color: #a5b4fc;
    border: 1px solid rgba(99, 102, 241, 0.3);
    line-height: 1.2;
    letter-spacing: 0.02em;
  }

  .brand-sub {
    font-size: 13px;
    color: #94a3b8;
    margin: 2px 0 0;
  }

  .header-actions {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .btn-primary {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 38px;
    padding: 0 16px;
    border-radius: var(--control-radius);
    background: var(--control-accent);
    color: #ffffff;
    font-size: 13px;
    font-weight: 600;
    box-shadow: inset 0 1px rgba(255,255,255,.14);
  }

  .btn-primary:hover {
    filter: brightness(1.1);
  }

  .btn-secondary {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 38px;
    padding: 0 16px;
    border-radius: var(--control-radius);
    background: var(--control-bg);
    border: 1px solid var(--control-border);
    color: #f8fafc;
    font-size: 13px;
    font-weight: 600;
  }

  .btn-secondary:hover {
    background: var(--control-hover);
  }

  .shortcut-banner, .banner-content {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .shortcut-banner {
    margin-top: 14px;
    justify-content: space-between;
    padding: 10px 14px;
    border-radius: var(--control-radius);
    background: #1a1d29;
    border: 1px solid #303444;
    font-size: 13px;
  }
  .banner-content { flex-shrink: 0; color: #cbd5e1; }
  .shortcut-banner h3 { margin: 0; font: inherit; }
  .shortcut-badge {
    text-align: right;
    color: #c5c7ff;
    font-weight: 600;
  }

  .timer-control { position: relative; display: flex; }
  .timer-button { padding: 0; width: 38px; justify-content: center; }
  .timer-button[aria-expanded="true"] { background: var(--control-selected); border-color: #8886f6; }
  .timer-options {
    display: grid;
    gap: 2px;
    min-width: 132px;
    width: max-content;
    position: absolute;
    top: calc(100% + 7px);
    right: 0;
    z-index: 20;
    background: #20232f;
    border: 1px solid #424655;
    box-shadow: 0 8px 24px #0006;
    border-radius: 11px;
    padding: 5px;
  }
  .timer-options button {
    appearance: none;
    background: transparent;
    color: #f1f5f9;
    font-size: 13px;
    font-weight: 500;
    font-variant-numeric: tabular-nums;
    text-align: left;
    padding: 0 11px;
    height: 34px;
    border-radius: 6px;
    transition: background .1s;
  }
  .timer-options button:hover, .timer-options button:focus-visible { background: #404469; color: white; }
  .header-actions button:focus-visible { outline: 2px solid var(--control-focus); outline-offset: 1px; }
  @media (max-width: 760px) {
    .brand-sub { display: none; }
    .header-actions { gap: 6px; }
  }

  .status-alert {
    margin-top: 16px;
    padding: 10px 14px;
    border-radius: 8px;
    background: rgba(239, 68, 68, 0.15);
    border: 1px solid rgba(239, 68, 68, 0.3);
    color: #fca5a5;
    font-size: 13px;
  }
</style>
