<script lang="ts">
  import { appearancePresets, addNamedPreset, loadImage, type Appearance, type NamedPreset, type Aspect, type BackgroundKind } from "$lib/editor/appearance";
  import { editorLabels } from "$lib/editor/labels";
  import type { UiLang } from "$lib/i18n";

  let { value, lang, onchange, onerror }: {
    value: Appearance; lang: UiLang; onchange: (value: Appearance) => void; onerror: (message: string) => void;
  } = $props();
  const t = $derived(editorLabels[lang]);
  let name = $state("");
  let presets = $state<NamedPreset[]>([]);
  import { onMount } from "svelte";
  const key = "eisen.editor.appearance.presets";
  onMount(() => {
    try { presets = JSON.parse(localStorage.getItem(key) ?? "[]"); } catch { /* storage unavailable */ }
  });
  function update(patch: Partial<Appearance>) { onchange({ ...value, ...patch }); }
  function save(next: NamedPreset[]) {
    try { localStorage.setItem(key, JSON.stringify(next)); presets = next; }
    catch { onerror(t.imageError); }
  }
  function chooseImage(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      const src = reader.result;
      if (typeof src !== "string") return;
      void loadImage(src).then(() => update({ image: src, background: "image" }), () => onerror(t.imageError));
    };
    reader.onerror = () => onerror(t.imageError);
    reader.readAsDataURL(file);
    input.value = "";
  }
  function background(kind: BackgroundKind) { update({ background: kind }); }
  const aspects: Aspect[] = ["original", "1:1", "4:3", "16:9", "3:2", "9:16"];
</script>

<section class="panel" data-appearance-panel aria-label={t.appearance}>
  <label><input type="checkbox" checked={value.enabled} onchange={(e) => update({ enabled: e.currentTarget.checked })} /> {t.enabled}</label>
  {#if value.enabled}
    <div class="row">
      {#each ["gradient", "solid", "image"] as kind}
        <button class:active={value.background === kind} onclick={() => background(kind as BackgroundKind)}>{t[kind as BackgroundKind]}</button>
      {/each}
    </div>
    {#if value.background === "gradient"}
      <label>{t.startColor}<input type="color" value={value.gradientStart} oninput={(e) => update({ gradientStart: e.currentTarget.value })} /></label>
      <label>{t.endColor}<input type="color" value={value.gradientEnd} oninput={(e) => update({ gradientEnd: e.currentTarget.value })} /></label>
    {:else if value.background === "solid"}
      <label>{t.color}<input type="color" value={value.color} oninput={(e) => update({ color: e.currentTarget.value })} /></label>
    {:else}
      <label>{t.chooseImage}<input type="file" accept="image/*" onchange={chooseImage} /></label>
    {/if}
    {#each ["padding", "radius", "shadow"] as field}
      {@const k = field as "padding" | "radius" | "shadow"}
      <label>{t[k]} <output>{value[k]}</output><input type="range" min="0" max={k === "padding" ? 160 : 64} value={value[k]} oninput={(e) => update({ [k]: Number(e.currentTarget.value) })} /></label>
    {/each}
    <label>{t.aspect}
      <select value={value.aspect} onchange={(e) => update({ aspect: e.currentTarget.value as Aspect })}>
        {#each aspects as aspect}<option value={aspect}>{aspect === "original" ? t.original : aspect}</option>{/each}
      </select>
    </label>
    <label>{t.presets}
      <select onchange={(e) => {
        const index = Number(e.currentTarget.value);
        if (index < 0) return;
        const p = [...appearancePresets, ...presets][index];
        if (p) update({ ...p.values, enabled: true });
        e.currentTarget.value = "-1";
      }}>
        <option value="-1">—</option>
        {#each [...appearancePresets, ...presets] as preset, i}<option value={i}>{preset.name}</option>{/each}
      </select>
    </label>
    <input aria-label={t.presetName} placeholder={t.presetName} bind:value={name} />
    <div class="row">
      <button disabled={!name.trim()} onclick={() => { save(addNamedPreset(presets, name, value)); name = ""; }}>{t.savePreset}</button>
      <button disabled={!presets.some((p) => p.name === name.trim())} onclick={() => save(presets.filter((p) => p.name !== name.trim()))}>{t.deletePreset}</button>
    </div>
  {/if}
  <label><input type="checkbox" checked={value.keepOpen} onchange={(e) => update({ keepOpen: e.currentTarget.checked })} /> {t.keepOpen}</label>
</section>

<style>
  .panel { position: fixed; right: 12px; top: 50px; z-index: 35; width: 248px; max-height: calc(100vh - 68px); overflow: auto; box-sizing: border-box; padding: 14px; border: 1px solid #394052; border-radius: 12px; background: #191c27; color: #e2e8f0; font-size: 12px; display: grid; gap: 10px; box-shadow: 0 8px 24px #0006; }
  label { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; }
  input[type=range], select, input[type=file], input:not([type]) { width: 100%; box-sizing: border-box; }
  input[type=file] { font-size: 11px; }
  input[type=color] { margin-left: auto; }
  output { margin-left: auto; }
  button, select, input:not([type]) { background: #292e3e; color: inherit; border: 1px solid #41485d; border-radius: 5px; padding: 5px; }
  button.active { border-color: #818cf8; }
  button:disabled { opacity: .5; }
  .row { display: flex; gap: 5px; }
</style>
