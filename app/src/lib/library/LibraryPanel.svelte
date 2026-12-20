<script lang="ts">
  import { onMount } from "svelte";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { Camera, Copy, Edit3, Eye, History, ImagePlus, Pin, Search, Star } from "@lucide/svelte";
  import * as api from "$lib/api";
  import { i18n, lang } from "$lib/i18n";
  import * as library from "./api";
  import { libraryLabels } from "./labels";
  import Thumbnail from "./Thumbnail.svelte";

  let { copied, fail }: { copied: () => void; fail: (message: string) => void } = $props();
  const t = $derived($i18n);
  const l = $derived(libraryLabels[$lang]);
  const commandKey = typeof navigator !== "undefined" && /Mac/.test(navigator.platform) ? "⌘" : "Ctrl+";
  const PAGE_SIZE = 48;
  const PALETTE_SIZE = 20;

  let snapshot = $state<library.LibrarySnapshot>();
  let settingsDraft = $state<library.LibrarySettings>();
  let excludedText = $state("");
  let newName = $state("");
  let rename = $state("");
  let text = $state("");
  let appFilter = $state("");
  let collection = $state("");
  let after = $state("");
  let before = $state("");
  let favorites = $state(false);
  let pinnedOnly = $state(false);
  let limit = $state(PAGE_SIZE);
  let selectedPath = $state("");
  let ready = $state(false);
  let working = $state(false);
  let fetchError = $state(false);
  let appliedQuery = $state.raw<library.LibraryQuery>();
  let request = 0;
  let invalidation: ReturnType<typeof setTimeout> | undefined;

  let upload = $state<HTMLInputElement>();
  let palette = $state<HTMLDialogElement>();
  let paletteInput = $state<HTMLInputElement>();
  let paletteList = $state<HTMLDivElement>();
  let preview = $state<HTMLDialogElement>();
  let previewItem = $state<library.LibraryItem>();
  let previewSrc = $state("");
  let previewFailed = $state(false);
  let previewRequest = 0;
  let trashDialog = $state<HTMLDialogElement>();
  let trashItem = $state<library.LibraryItem>();
  let items = $derived(snapshot?.items ?? []);
  let selected = $derived(items.find((item) => item.path === selectedPath) ?? items[0]);
  let filtered = $derived(Boolean(text || appFilter || collection || after || before || favorites || pinnedOnly));
  let query = $derived<library.LibraryQuery>({
    text,
    sourceApp: appFilter || null,
    collection: collection || null,
    after: dayStart(after),
    before: dayStart(before, true),
    favorite: favorites,
    pinned: pinnedOnly,
  });
  let paletteItems = $derived(appliedQuery === query ? items.slice(0, PALETTE_SIZE) : []);

  function dayStart(value: string, next = false): number | null {
    if (!value) return null;
    const date = new Date(`${value}T00:00:00`);
    if (next) date.setDate(date.getDate() + 1);
    const millis = date.getTime();
    return Number.isFinite(millis) ? Math.max(0, millis) : null;
  }

  function formattedDate(value: number) {
    return new Intl.DateTimeFormat($lang, { dateStyle: "medium" }).format(value);
  }

  async function refresh(currentQuery: library.LibraryQuery) {
    const sequence = ++request;
    try {
      const result = await library.list(currentQuery);
      if (sequence !== request) return;
      snapshot = result;
      appliedQuery = currentQuery;
      fetchError = false;
    } catch (error) {
      if (sequence !== request) return;
      fetchError = true;
      fail(String(error));
    }
  }

  function invalidate() {
    clearTimeout(invalidation);
    invalidation = setTimeout(() => void refresh(query), 120);
  }

  onMount(() => {
    let destroyed = false;
    const cleanups: Array<() => void> = [];
    const subscriptions = ["library-changed", "history"].map((event) =>
      listen(event, invalidate).then((stop) => {
        if (destroyed) stop();
        else cleanups.push(stop);
      }),
    );
    void Promise.allSettled(subscriptions).then(() => {
      if (!destroyed) ready = true;
    });
    return () => {
      destroyed = true;
      for (const stop of cleanups) stop();
      clearTimeout(invalidation);
      request += 1;
    };
  });

  $effect(() => {
    const currentQuery = query;
    if (!ready) return;
    request += 1;
    limit = PAGE_SIZE;
    const timer = setTimeout(() => void refresh(currentQuery), currentQuery.text ? 140 : 0);
    return () => clearTimeout(timer);
  });

  function openDialog(dialog: HTMLDialogElement | undefined) {
    if (dialog && !dialog.open) dialog.showModal();
  }

  function openPalette() {
    openDialog(palette);
    paletteInput?.focus();
    paletteInput?.select();
  }

  async function openPreview(item: library.LibraryItem) {
    if (!item.version) return;
    const sequence = ++previewRequest;
    previewItem = item;
    previewSrc = "";
    previewFailed = false;
    openDialog(preview);
    try {
      const file = await library.preview(item.path, item.version);
      if (previewRequest === sequence) previewSrc = convertFileSrc(file);
    } catch {
      if (previewRequest === sequence) previewFailed = true;
    }
  }

  function closePreview() {
    previewRequest += 1;
    previewItem = undefined;
    previewSrc = "";
    previewFailed = false;
    // Focus returns to the dialog underneath.
  }

  function movePalette(delta: number) {
    const index = paletteItems.findIndex((item) => item.path === selected?.path);
    const next = paletteItems[Math.max(0, Math.min(paletteItems.length - 1, index + delta))];
    if (!next) return;
    selectedPath = next.path;
    paletteList?.querySelectorAll("button")[Math.max(0, Math.min(paletteItems.length - 1, index + delta))]?.focus();
  }

  function keyboard(event: KeyboardEvent) {
    if ((event.metaKey || event.ctrlKey) && !event.altKey && event.key.toLowerCase() === "k") {
      event.preventDefault();
      if (!preview?.open && !trashDialog?.open) openPalette();
      return;
    }
    if (event.defaultPrevented || event.isComposing || event.metaKey || event.ctrlKey || event.altKey || event.repeat) return;
    if (preview?.open) {
      if (event.key === " " && event.target === preview) {
        event.preventDefault();
        preview.close();
      }
      return;
    }
    const target = event.target instanceof HTMLElement ? event.target : null;
    if (palette?.open) {
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        movePalette(target === paletteInput && event.key === "ArrowDown" ? 0 : event.key === "ArrowDown" ? 1 : -1);
        return;
      }
      const chosen = paletteItems.find((item) => item.path === selectedPath) ?? paletteItems[0];
      if (chosen && event.key === "Enter" && (target === paletteInput || paletteList?.contains(target))) {
        event.preventDefault();
        void copyItem(chosen);
      } else if (chosen && target && paletteList?.contains(target)) {
        itemKeyboard(event, chosen);
      }
    }
  }

  function itemKeyboard(event: KeyboardEvent, item: library.LibraryItem) {
    if (event.defaultPrevented || event.isComposing || event.metaKey || event.ctrlKey || event.altKey || event.repeat) return;
    if (event.key === " ") {
      event.preventDefault();
      void openPreview(item);
    } else if (event.key === "Enter") {
      event.preventDefault();
      void copyItem(item);
    } else if (event.key.toLowerCase() === "e") {
      event.preventDefault();
      void editItem(item);
    }
  }

  async function copyItem(item: library.LibraryItem) {
    try {
      await api.copyPath(item.path);
      copied();
    } catch (error) {
      fail(String(error));
    }
  }

  async function editItem(item: library.LibraryItem) {
    try {
      await api.openInEditor(item.path);
      palette?.close();
    } catch (error) {
      fail(`${t.settings.reopenFailed}: ${String(error)}`);
    }
  }

  async function mutate(work: () => Promise<void>) {
    if (working) return false;
    working = true;
    try {
      await work();
      await refresh(query);
      return true;
    } catch (error) {
      fail(String(error));
      return false;
    } finally {
      working = false;
    }
  }

  function update(item: library.LibraryItem, action: library.ItemAction) {
    return mutate(() => library.updateItem(item.path, action));
  }

  function startTrash(item: library.LibraryItem) {
    trashItem = item;
    openDialog(trashDialog);
  }

  async function trashCapture() {
    const item = trashItem;
    const version = item?.version;
    if (!item || !version) return;
    if (await mutate(() => library.trash(item.path, version))) trashDialog?.close();
  }

  async function createCollection(event: SubmitEvent) {
    event.preventDefault();
    const name = newName.trim();
    if (name && await mutate(() => library.updateCollection({ kind: "create", name }))) {
      newName = "";
      collection = name;
    }
  }

  async function renameCollection(event: SubmitEvent) {
    event.preventDefault();
    const name = collection;
    const replacement = rename.trim();
    if (replacement && await mutate(() => library.updateCollection({ kind: "rename", name, replacement }))) {
      rename = "";
      collection = replacement;
    }
  }

  async function deleteCollection() {
    const name = collection;
    if (await mutate(() => library.updateCollection({ kind: "remove", name }))) collection = "";
  }

  function openSettings(event: Event) {
    if (!(event.currentTarget instanceof HTMLDetailsElement) || !event.currentTarget.open || !snapshot) return;
    settingsDraft = { ...snapshot.settings };
    excludedText = settingsDraft.excludedApps.join("\n");
  }

  async function saveSettings(event: SubmitEvent) {
    event.preventDefault();
    if (!settingsDraft) return;
    const settings = {
      ...settingsDraft,
      maxAgeDays: settingsDraft.maxAgeDays || null,
      maxSizeMib: settingsDraft.maxSizeMib || null,
      excludedApps: excludedText.split("\n").map((app) => app.trim()).filter(Boolean),
    };
    if (await mutate(() => library.updateSettings(settings))) settingsDraft = { ...settings };
  }

  async function importFile(file: Blob) {
    try {
      await library.importImage(file);
    } catch (error) {
      fail(`${l.importFailed}: ${String(error)}`);
    }
  }

  function paste(event: ClipboardEvent) {
    if (event.target instanceof HTMLElement && event.target.closest("input, textarea, [contenteditable=true]")) return;
    const file = Array.from(event.clipboardData?.files ?? []).find((file) => file.type.startsWith("image/"));
    if (file) {
      event.preventDefault();
      void importFile(file);
    }
  }
</script>

<svelte:window onkeydown={keyboard} onpaste={paste} onfocus={invalidate} />

<section class="library" aria-labelledby="library-title">
  <header class="section-header">
    <h2 id="library-title"><History size={18} /> {l.title}</h2>
    <div class="section-actions">
      <input
        bind:this={upload}
        type="file"
        accept="image/png,image/jpeg"
        hidden
        onchange={(event) => {
          const file = event.currentTarget.files?.item(0);
          if (file) void importFile(file);
          event.currentTarget.value = "";
        }}
      />
      <button type="button" onclick={() => upload?.click()}><ImagePlus size={16} /> {l.import}</button>
      <button type="button" aria-label={l.openSearch} onclick={openPalette}><Search size={16} /> <kbd>{commandKey}K</kbd></button>
    </div>
  </header>

  <div class="search">
    <Search size={17} />
    <input type="search" aria-label={l.search} placeholder={l.search} bind:value={text} />
  </div>

  <div class="filters">
    <select aria-label={l.allApps} bind:value={appFilter}>
      <option value="">{l.allApps}</option>
      {#each snapshot?.apps ?? [] as app (app)}
        <option value={app}>{app}</option>
      {/each}
    </select>
    <select aria-label={l.allCollections} bind:value={collection}>
      <option value="">{l.allCollections}</option>
      {#each snapshot?.collections ?? [] as name (name)}
        <option value={name}>{name}</option>
      {/each}
    </select>
    <label>{l.from} <input type="date" bind:value={after} /></label>
    <label>{l.through} <input type="date" bind:value={before} /></label>
    <button type="button" aria-pressed={favorites} onclick={() => { favorites = !favorites; }}><Star size={14} /> {l.favorites}</button>
    <button type="button" aria-pressed={pinnedOnly} onclick={() => { pinnedOnly = !pinnedOnly; }}><Pin size={14} /> {l.pinned}</button>
  </div>

  <div class="tools">
    <details>
      <summary>{l.assignCollection}</summary>
      <div class="details-panel">
        <form onsubmit={createCollection}>
          <input aria-label={l.collectionName} placeholder={l.collectionName} bind:value={newName} maxlength={80} required />
          <button type="submit" disabled={working}>{l.createCollection}</button>
        </form>
        {#if collection}
          <form onsubmit={renameCollection}>
            <input aria-label={l.renameCollection} placeholder={collection} maxlength={80} bind:value={rename} required />
            <button type="submit" disabled={working}>{l.renameCollection}</button>
            <button type="button" disabled={working} onclick={deleteCollection}>{l.deleteCollection}</button>
          </form>
        {/if}
      </div>
    </details>
    {#if snapshot}
      <details ontoggle={openSettings}>
        <summary>{l.librarySettings}</summary>
        {#if settingsDraft}
          <form class="details-panel settings-form" onsubmit={saveSettings}>
            <label><input type="checkbox" bind:checked={settingsDraft.ocrEnabled} /> {l.ocrEnabled}</label>
            <small>{l.ocrHint}</small>
            <label><input type="checkbox" bind:checked={settingsDraft.rememberCopies} /> {l.rememberCopies}</label>
            <label><input type="checkbox" bind:checked={settingsDraft.privateMode} /> {l.privateMode}</label>
            <label>{l.excludedApps}
              <textarea bind:value={excludedText} rows="2"></textarea>
            </label>
            <small>{l.excludedHint}</small>
            {#if snapshot.apps.length > 0}
              <select aria-label={l.addExcluded} value="" onchange={(event) => {
                const app = event.currentTarget.value;
                if (app && !excludedText.split("\n").includes(app)) {
                  excludedText = [excludedText.trim(), app].filter(Boolean).join("\n");
                }
                event.currentTarget.value = "";
              }}>
                <option value="">{l.addExcluded}</option>
                {#each snapshot.apps as app (app)}
                  <option value={app}>{app}</option>
                {/each}
              </select>
            {/if}
            <div class="filters retention">
              <label>{l.maxItems} <input type="number" min="1" max="5000" bind:value={settingsDraft.maxItems} required /></label>
              <label>{l.maxAge} <input type="number" min="1" max="4294967295" placeholder={l.unlimited} bind:value={settingsDraft.maxAgeDays} /></label>
              <label>{l.maxSize} <input type="number" min="1" max="4294967295" placeholder={l.unlimited} bind:value={settingsDraft.maxSizeMib} /></label>
            </div>
            <small>{l.retentionHint}</small>
            <button type="submit" disabled={working}>{l.saveSettings}</button>
          </form>
        {/if}
      </details>
    {/if}
    <details>
      <summary>{l.shortcuts}</summary>
      <div class="details-panel">
        <p><kbd>{commandKey}K</kbd> {l.librarySearchShortcut}</p>
        <p><kbd>{commandKey}V</kbd> {l.imagePasteShortcut}</p>
        <small>{l.keys}</small>
      </div>
    </details>
    <span class="count">{t.hub.itemCount.replace("{n}", String(items.length))}</span>
  </div>

  {#if !snapshot && !fetchError}
    <p class="empty" role="status">{l.loading}</p>
  {:else if items.length === 0 && !fetchError}
    <div class="empty">
      <Camera size={28} />
      <p>{filtered ? l.noMatches : t.settings.emptyHistory}</p>
    </div>
  {:else if items.length > 0}
    <div class="history-grid">
      {#each items.slice(0, limit) as item (item.path)}
        <article class="history-card">
          <button
            type="button"
            class="thumb-button"
            aria-label={`${l.preview} ${item.filename}`}
            disabled={!item.version}
            onclick={() => void openPreview(item)}
            onkeydown={(event) => itemKeyboard(event, item)}
          >
            {#key item.version}
              <Thumbnail path={item.path} version={item.version} />
            {/key}
          </button>
          <div class="card-info">
            <div class="file">
              <strong class="filename" title={item.path}>{item.filename}</strong>
              <small>
                {#if item.createdAt}{formattedDate(item.createdAt)}{/if}
                {#if item.sourceApp} · {item.sourceApp}{/if}
                {#if item.managedCopy} · {l.copyOnly}{/if}
              </small>
            </div>
            <div class="actions">
              <button type="button" class="icon" disabled={working} aria-pressed={item.favorite} aria-label={item.favorite ? l.unfavorite : l.favorite} title={item.favorite ? l.unfavorite : l.favorite} onclick={() => void update(item, { kind: "favorite", enabled: !item.favorite })}><Star size={15} /></button>
              <button type="button" class="icon" disabled={working} aria-pressed={item.pinned} aria-label={item.pinned ? l.unpin : l.pin} title={item.pinned ? l.unpin : l.pin} onclick={() => void update(item, { kind: "pin", enabled: !item.pinned })}><Pin size={15} /></button>
              <button type="button" class="icon" disabled={!item.version} aria-label={t.hub.copyToClipboard} title={t.hub.copyToClipboard} onclick={() => void copyItem(item)}><Copy size={15} /></button>
              <button type="button" class="icon" disabled={!item.version} aria-label={t.hub.reopen} title={t.hub.reopen} onclick={() => void editItem(item)}><Edit3 size={15} /></button>
            </div>
            <details class="card-options">
              <summary>{l.options}</summary>
              {#if snapshot?.collections.length}
                <fieldset>
                  <legend>{l.assignCollection}</legend>
                  {#each snapshot.collections as name (name)}
                    <label>
                      <input
                        type="checkbox"
                        checked={item.collections.includes(name)}
                        disabled={working}
                        onchange={(event) => {
                          const checked = event.currentTarget.checked;
                          event.currentTarget.checked = !checked;
                          void update(item, { kind: checked ? "addToCollection" : "removeFromCollection", name });
                        }}
                      /> {name}
                    </label>
                  {/each}
                </fieldset>
              {/if}
              <button type="button" disabled={working} onclick={() => void update(item, { kind: "remove" })}>{l.remove}</button>
              <button type="button" class="danger" disabled={working || !item.canTrash} onclick={() => startTrash(item)}>{l.trash}</button>
            </details>
          </div>
        </article>
      {/each}
    </div>
    {#if items.length > limit}
      <button class="more" type="button" onclick={() => { limit += PAGE_SIZE; }}>{l.more}</button>
    {/if}
  {/if}
</section>

<dialog bind:this={palette} aria-label={l.openSearch}>
  <div class="dialog-header">
    <label class="search">
      <Search size={17} />
      <input bind:this={paletteInput} type="search" aria-label={l.search} placeholder={l.search} bind:value={text} />
    </label>
    <button type="button" onclick={() => palette?.close()}>{l.close}</button>
  </div>
  <div class="palette-results" bind:this={paletteList}>
    {#each paletteItems as item (item.path)}
      <button
        type="button"
        class="palette-result"
        data-selected={item.path === (selected?.path ?? paletteItems[0]?.path)}
        onfocus={() => { selectedPath = item.path; }}
        onclick={() => { selectedPath = item.path; void openPreview(item); }}
      >
        <Eye size={16} /> <span>{item.filename}</span>
      </button>
    {:else}
      <p>{appliedQuery === query ? l.noMatches : l.loading}</p>
    {/each}
  </div>
  <small>{l.keys}</small>
</dialog>

<dialog bind:this={preview} class="preview" aria-label={l.preview} onclose={closePreview}>
  <div class="dialog-header">
    <strong>{previewItem?.filename ?? l.preview}</strong>
    <button type="button" onclick={() => preview?.close()}>{l.close}</button>
  </div>
  {#if previewSrc}
    <img src={previewSrc} alt={previewItem?.filename ?? l.preview} onerror={() => { previewSrc = ""; previewFailed = true; }} />
  {:else if previewFailed}
    <p>{l.previewUnavailable}</p>
  {:else}
    <p role="status">{l.loading}</p>
  {/if}
  {#if previewItem}
    {@const item = previewItem}
    <div class="section-actions">
      <button type="button" onclick={() => void copyItem(item)}><Copy size={16} /> {t.hub.copyToClipboard}</button>
      <button type="button" onclick={() => { preview?.close(); void editItem(item); }}><Edit3 size={16} /> {t.hub.reopen}</button>
    </div>
  {/if}
</dialog>

<dialog bind:this={trashDialog} aria-labelledby="trash-title">
  <h2 id="trash-title">{l.trashTitle}</h2>
  <p>{l.trashBody}</p>
  <p>{trashItem?.filename}</p>
  <div class="section-actions">
    <button type="button" onclick={() => trashDialog?.close()}>{l.cancel}</button>
    <button type="button" class="danger" disabled={working} onclick={() => void trashCapture()}>{l.trash}</button>
  </div>
</dialog>

<style>
  .library { margin-top: 32px; }
  h2 { margin: 0; font-size: 18px; }
  .section-header, .section-actions, h2, .search, .filters, .tools, .dialog-header, .actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .section-header, .dialog-header { justify-content: space-between; }
  .section-actions, .filters, .tools { flex-wrap: wrap; }
  .search {
    margin: 12px 0;
    border: 1px solid var(--border, #394052);
    border-radius: 8px;
    padding: 0 10px;
    background: var(--bg-card, #1a1c28);
    color: var(--text-muted, #94a3b8);
  }
  .search input { flex: 1; min-width: 0; border: 0; background: transparent; }
  button, select, input:not([type="file"]), textarea {
    color: inherit;
    font: inherit;
    font-size: 13px;
  }
  button, select, input:not([type="checkbox"], [type="file"], [type="search"]), textarea {
    border: 1px solid var(--border, #394052);
    border-radius: 7px;
    background: var(--bg-card, #1a1c28);
    padding: 6px 9px;
  }
  button { display: inline-flex; gap: 6px; align-items: center; cursor: pointer; }
  button:hover:not(:disabled), button[aria-pressed="true"] {
    border-color: #818cf8;
    color: #c7d2fe;
  }
  button:disabled { opacity: 0.45; cursor: default; }
  input[type="search"] { padding: 9px 0; }
  input[type="number"] { width: 9rem; }
  input::placeholder { color: var(--text-muted, #94a3b8); }
  label, summary, small, .count { color: var(--text-muted, #94a3b8); font-size: 12px; }
  summary { cursor: pointer; }
  .tools { margin: 12px 0; align-items: start; column-gap: 16px; }
  .count { margin-left: auto; }
  .details-panel {
    display: grid;
    justify-items: start;
    gap: 8px;
    padding: 10px;
    margin-top: 4px;
    border: 1px solid var(--border, #394052);
    border-radius: 8px;
    background: var(--bg-card, #1a1c28);
  }
  form { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; }
  textarea { display: block; width: min(55vw, 28rem); }
  .settings-form { display: grid; }
  .retention label { display: grid; gap: 4px; }
  .history-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 12px; }
  .history-card {
    min-width: 0;
    border: 1px solid var(--border, #394052);
    border-radius: 10px;
    background: var(--bg-card, #1a1c28);
  }
  .thumb-button { display: block; width: 100%; padding: 0; border: 0; border-radius: 9px 9px 0 0; overflow: hidden; }
  .card-info { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 6px; padding: 8px; }
  .file > * { display: block; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .filename { font-size: 12px; }
  .icon { padding: 4px; border-color: transparent; }
  .actions { gap: 1px; }
  .card-options { grid-column: 1 / -1; }
  .card-options button { margin: 4px 0; }
  fieldset { display: grid; border: 1px solid var(--border, #394052); margin: 4px 0; }
  legend { color: var(--text-muted, #94a3b8); font-size: 12px; }
  .danger { color: #fca5a5; }
  .more { margin: 12px 0; }
  .empty { display: grid; justify-items: center; color: var(--text-muted, #94a3b8); padding: 40px 8px; border: 1px dashed var(--border, #394052); border-radius: 8px; }
  dialog { width: min(32rem, 85vw); background: var(--bg-card, #1a1c28); color: var(--text-main, #f8fafc); border: 1px solid var(--border, #394052); border-radius: 12px; padding: 16px; }
  dialog::backdrop { background: #070a12b3; }
  .dialog-header .search { margin-top: 0; flex: 1; }
  .palette-results { display: grid; gap: 4px; max-height: 42vh; overflow: auto; margin-bottom: 8px; }
  .palette-result[data-selected="true"] { border-color: #818cf8; }
  .preview { width: min(70rem, 88vw); }
  .preview img { display: block; width: 100%; max-height: 70vh; object-fit: contain; margin: 10px 0; }
  kbd { font: inherit; font-size: 11px; }
</style>
