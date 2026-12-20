<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { lang } from "$lib/i18n";
  import { isWindowsUserAgent } from "$lib/hotkeyOptions";
  import type { OverlayDisplay, Rect } from "$lib/overlay/geometry";
  let { display, onclose, ondone }: { display: OverlayDisplay; onclose: () => void; ondone: () => void } = $props();
  type Choice = { id: number; rect: Rect; name: string };
  let choices = $state<Choice[]>([]);
  let pending = $state(true);
  let error = $state("");
  let shadow = $state(false);
  let transparent = $state(true);
  let contentOnly = $state(false);
  let trim = $state(32);
  let windows = $state(false);
  const vi = $derived($lang === "vi");
  const k = $derived(display.cssPerVirtual);
  const origin = $derived(display.virtualRect);
  onMount(() => {
    windows = isWindowsUserAgent(navigator.userAgent);
    invoke<Choice[]>("cmd_window_list").then(rows => choices = rows.filter(({rect:r}) =>
      r.left < origin.left+origin.width && r.left+r.width > origin.left &&
      r.top < origin.top+origin.height && r.top+r.height > origin.top
    ).reverse()).catch(e => error = String(e)).finally(() => pending = false);
  });
  async function select(id: number) {
    if (pending) return;
    pending = true;
    try {
      await invoke("cmd_capture_window", { id, shadow, transparent, contentOnly, trim });
      ondone();
    } catch (e) {
      error = String(e);
      pending = false;
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="picker" onpointerdown={(e) => e.stopPropagation()}>
  {#each choices as choice (choice.id)}
    {@const r = choice.rect}
    <button class="target" disabled={pending} aria-label={choice.name}
      style:left={(r.left-origin.left)*k + 'px'} style:top={(r.top-origin.top)*k + 'px'}
      style:width={r.width*k + 'px'} style:height={r.height*k + 'px'} onclick={() => select(choice.id)}>
      <span>{choice.name}</span>
    </button>
  {/each}
  <section>
    <strong>{pending ? "…" : choices.length ? vi ? "Chọn cửa sổ" : "Select window" : vi ? "Không có cửa sổ" : "No windows"}</strong>
    {#if !windows}<label><input type="checkbox" disabled={contentOnly} bind:checked={shadow} />{vi ? "Bóng" : "Shadow"}</label>{/if}
    <label><input type="checkbox" bind:checked={transparent} />{vi ? "Nền trong suốt" : "Transparency"}</label>
    <label><input type="checkbox" bind:checked={contentOnly} />{vi ? "Cắt thanh tiêu đề" : "Trim title bar"}</label>
    {#if contentOnly}<label><input type="number" min="0" max="500" bind:value={trim} /> px</label>{/if}
    <button onclick={onclose}>Esc</button>
    {#if error}<small role="alert">{error}</small>{/if}
  </section>
</div>
<style>
  .picker { position: fixed; inset: 0; z-index: 100; overflow: hidden; color: white; background: #0003; }
  .target { position: absolute; display: grid; place-items: center; border: 0; background: transparent; cursor: crosshair; }
  .target:hover, .target:focus-visible { box-shadow: inset 0 0 0 3px #82baff; background: #5896ff40; }
  .target span { opacity: 0; padding: 6px 12px; border-radius: 6px; background: #162036ef; color: white; }
  .target:hover span, .target:focus-visible span { opacity: 1; }
  section { position: fixed; bottom: 32px; left: 50%; transform: translateX(-50%); display: flex; align-items: center; gap: 16px; padding: 12px 18px; background: #181923f5; border: 1px solid #ffffff40; border-radius: 14px; font-size: 13px; white-space: nowrap; }
  label { display: flex; gap: 5px; align-items: center; }
  section button, input[type=number] { background: #ffffff21; color: white; padding: 5px; border: 0; border-radius: 6px; }
  small { position: absolute; bottom: 100%; background: #782d2d; padding: 10px; }
</style>
