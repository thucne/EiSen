<script lang="ts" module>
  const MAX_ACTIVE = 3;
  let active = 0;
  const pending: Array<() => void> = [];

  function loadNext() {
    if (active < MAX_ACTIVE) pending.shift()?.();
  }
</script>

<script lang="ts">
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { ImageOff } from "@lucide/svelte";
  import { thumbnail } from "./api";

  let { path, version }: { path: string; version: string | null } = $props();
  let src = $state<string | null>(null);

  function visible(node: HTMLElement) {
    if (!version) return;
    const requestedVersion = version;
    let live = true;
    let queued = false;
    const job = () => {
      active += 1;
      void thumbnail(path, requestedVersion)
        .then((file) => { if (live && file) src = convertFileSrc(file); })
        .catch(() => {})
        .finally(() => { active -= 1; loadNext(); });
    };
    const start = () => {
      if (queued) return;
      queued = true;
      pending.push(job);
      loadNext();
    };
    const observer = typeof IntersectionObserver === "undefined" ? null : new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) {
        observer?.disconnect();
        start();
      }
    });
    if (observer) observer.observe(node);
    else start();
    return {
      destroy() {
        live = false;
        observer?.disconnect();
        const index = pending.indexOf(job);
        if (index >= 0) pending.splice(index, 1);
      },
    };
  }
</script>

<div class="thumbnail" use:visible>
  {#if src}
    <img {src} alt="" decoding="async" onerror={() => { src = null; }} />
  {:else}
    <ImageOff size={24} aria-hidden="true" />
  {/if}
</div>

<style>
  .thumbnail {
    display: grid;
    place-items: center;
    aspect-ratio: 16 / 9;
    overflow: hidden;
    background: var(--bg-card);
    color: var(--text-muted);
  }
  img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
</style>
