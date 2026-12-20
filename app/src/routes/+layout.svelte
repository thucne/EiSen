<script lang="ts">
  import "../app.css";
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { listen } from "@tauri-apps/api/event";
  import { isWindowsUserAgent } from "$lib/hotkeyOptions";
  import { watchLang } from "$lib/i18n";

  let { children } = $props();

  function onGlobalKeyDown(e: KeyboardEvent) {
    if (
      !isWindowsUserAgent(navigator.userAgent) &&
      e.metaKey &&
      !e.ctrlKey &&
      !e.altKey &&
      !e.shiftKey &&
      e.key.toLowerCase() === "q"
    ) {
      e.preventDefault();
    }
  }

  onMount(() => {
    const path = window.location.pathname;
    if (
      isWindowsUserAgent(navigator.userAgent) &&
      !path.startsWith("/overlay") &&
      !path.startsWith("/pin") &&
      !path.startsWith("/feedback")
    ) {
      document.documentElement.classList.add("windows-surface");
    }
    let un: (() => void) | undefined;
    let unShowHistory: (() => void) | undefined;
    let cancelled = false;
    void watchLang().then((fn) => {
      if (cancelled) fn();
      else un = fn;
    });
    void listen("show-history", () => {
      void goto("/");
    }).then((fn) => {
      if (cancelled) fn();
      else unShowHistory = fn;
    }).catch(() => {});
    return () => {
      cancelled = true;
      un?.();
      unShowHistory?.();
    };
  });
</script>

<svelte:window onkeydown={onGlobalKeyDown} />

{@render children()}
