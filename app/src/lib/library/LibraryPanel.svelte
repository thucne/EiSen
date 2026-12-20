<script lang="ts">
  import { onMount } from "svelte";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import {
    Camera, ChevronDown, Copy, Edit3, Eye, Folder, History, ImagePlus, Keyboard,
    Pin, Search, Settings2, SlidersHorizontal, Star, X,
  } from "@lucide/svelte";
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
  type Panel = "collections" | "settings" | "keys";
  let panel = $state<Panel | null>(null);
  let filtersOpen = $state(false);
  let settingsTrigger = $state<HTMLButtonElement>();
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
  const filterCount = $derived([appFilter, collection, after, before].filter(Boolean).length);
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
      filtersOpen = true;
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

  function togglePanel(next: Panel) {
    panel = panel === next ? null : next;
    if (panel === "collections") filtersOpen = true;
    if (panel === "settings" && snapshot && !settingsDraft) {
      settingsDraft = { ...snapshot.settings };
      excludedText = settingsDraft.excludedApps.join("\n");
    }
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
    if (await mutate(() => library.updateSettings(settings))) {
      settingsDraft = undefined;
      if (panel === "settings") {
        panel = null;
        settingsTrigger?.focus();
      }
    }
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
    </div>
  </header>

  <div class="search-row">
    <div class="search">
      <Search size={17} />
      <input type="search" aria-label={l.search} placeholder={l.search} bind:value={text} />
      <button type="button" aria-label={l.openSearch} title={l.openSearch} onclick={openPalette}><kbd>{commandKey}K</kbd></button>
    </div>
    <button type="button" aria-pressed={favorites} onclick={() => { favorites = !favorites; }}><Star size={14} /> {l.favorites}</button>
    <button type="button" aria-pressed={pinnedOnly} onclick={() => { pinnedOnly = !pinnedOnly; }}><Pin size={14} /> {l.pinned}</button>
    <button type="button" class:has-filters={filterCount > 0} aria-expanded={filtersOpen}
      aria-controls="advanced-filters" onclick={() => { filtersOpen = !filtersOpen; }}>
      <SlidersHorizontal size={15} /> {filterCount ? `${l.filters} (${filterCount})` : l.filters}
    </button>
  </div>

  <div id="advanced-filters" class="filters" hidden={!filtersOpen}>
    <div class="select">
      <select aria-label={l.allApps} bind:value={appFilter}>
        <option value="">{l.allApps}</option>
        {#each snapshot?.apps ?? [] as app (app)}
          <option value={app}>{app}</option>
        {/each}
      </select>
      <ChevronDown size={14} />
    </div>
    <div class="select">
      <select aria-label={l.allCollections} bind:value={collection}>
        <option value="">{l.allCollections}</option>
        {#each snapshot?.collections ?? [] as name (name)}
          <option value={name}>{name}</option>
        {/each}
      </select>
      <ChevronDown size={14} />
    </div>
    <label>{l.from} <input type="date" bind:value={after} /></label>
    <label>{l.through} <input type="date" bind:value={before} /></label>
    <button type="button" class="icon" aria-label={l.clearFilters} title={l.clearFilters} disabled={!filterCount}
      onclick={() => { appFilter = collection = after = before = ""; }}><X size={16} /></button>
  </div>

  <div class="tools">
    <button type="button" aria-expanded={panel === "collections"} onclick={() => togglePanel("collections")}>
      <Folder size={15} /> {l.assignCollection}
    </button>
    {#if snapshot}
      <button type="button" bind:this={settingsTrigger} aria-expanded={panel === "settings"} onclick={() => togglePanel("settings")}>
        <Settings2 size={15} /> {l.librarySettings}
      </button>
    {/if}
    <button type="button" aria-expanded={panel === "keys"} onclick={() => togglePanel("keys")}>
      <Keyboard size={15} /> {l.shortcuts}
    </button>
    <span class="count">{t.hub.itemCount.replace("{n}", String(items.length))}</span>
  </div>

  {#if panel === "collections"}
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
  {:else if panel === "settings" && snapshot && settingsDraft}
    <form class="details-panel settings-form" onsubmit={saveSettings}>
      <fieldset class="preferences" disabled={working}>
        <div class="switches">
          <div>
            <label>{l.ocrEnabled} <input type="checkbox" role="switch" bind:checked={settingsDraft.ocrEnabled} /></label>
            <small>{l.ocrHint}</small>
          </div>
          <label>{l.rememberCopies} <input type="checkbox" role="switch" bind:checked={settingsDraft.rememberCopies} /></label>
          <label>{l.privateMode} <input type="checkbox" role="switch" bind:checked={settingsDraft.privateMode} /></label>
        </div>
        <div class="excluded">
          <label>{l.excludedApps}
            <textarea bind:value={excludedText} rows="2"></textarea>
          </label>
          {#if snapshot.apps.length > 0}
            <div class="select">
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
              <ChevronDown size={14} />
            </div>
          {/if}
          <small>{l.excludedHint}</small>
        </div>
      </fieldset>
      <fieldset class="retention" disabled={working}>
        <label>{l.maxItems} <input type="number" min="1" max="5000" bind:value={settingsDraft.maxItems} required /></label>
        <label>{l.maxAge} <input type="number" min="1" max="4294967295" placeholder={l.unlimited} bind:value={settingsDraft.maxAgeDays} /></label>
        <label>{l.maxSize} <input type="number" min="1" max="4294967295" placeholder={l.unlimited} bind:value={settingsDraft.maxSizeMib} /></label>
      </fieldset>
      <footer>
        <small>{l.retentionHint}</small>
        <button class="primary" type="submit" disabled={working}>{l.saveSettings}</button>
      </footer>
    </form>
  {:else if panel === "keys"}
    <div class="details-panel shortcuts">
      <p><kbd>{commandKey}K</kbd> {l.librarySearchShortcut}</p>
      <p><kbd>{commandKey}V</kbd> {l.imagePasteShortcut}</p>
      <small>{l.keys}</small>
    </div>
  {/if}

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
              <summary>{l.options} <ChevronDown size={14} /></summary>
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
  .library, dialog {
    color-scheme: dark;
    font-size: 13px;
    line-height: 1.45;
    --field: #141620;
    --secondary: #aab5ca;
  }
  .library { margin-top: 24px; container-type: inline-size; }
  h2 { margin: 0; font-size: 17px; }
  .section-header, .section-actions, h2, .search, .tools, .dialog-header, .actions,
  .details-panel form, footer {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .section-header, .dialog-header, footer { justify-content: space-between; }
  .section-actions, .tools, .details-panel form { flex-wrap: wrap; }
  button, select, input:not([type="file"]), textarea {
    font: inherit;
    color: #e2e8f0;
    margin: 0;
    min-width: 0;
  }
  button, select, input:not([type="checkbox"], [type="file"], [type="search"]), textarea, .search {
    border: 1px solid var(--control-border);
    background: var(--field);
    border-radius: var(--control-radius);
    padding: 0 11px;
    height: var(--control-height);
  }
  select, textarea, input[type="number"] { width: 100%; }
  textarea { height: auto; min-height: 66px; padding: 8px 10px; resize: vertical; }
  button {
    appearance: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    background: var(--control-bg);
    font-weight: 500;
    white-space: nowrap;
    transition: background .12s, color .12s, border-color .12s;
  }
  button:hover:not(:disabled), select:hover, summary:hover {
    background: var(--control-hover);
    color: white;
  }
  .library button:is([aria-pressed="true"], [aria-expanded="true"], .has-filters) {
    background: var(--control-selected);
    border-color: #686bb6;
    color: #dcdeff;
  }
  button[aria-pressed="true"] :global(svg) { fill: currentColor; }
  button:disabled { opacity: .48; cursor: default; }
  button:focus-visible, select:focus-visible, summary:focus-visible,
  input:not([type="search"]):focus-visible, textarea:focus-visible, .search:focus-within {
    outline: 2px solid var(--control-focus);
    outline-offset: 1px;
  }
  .search-row, .filters:not([hidden]) {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto auto;
    gap: 8px;
    margin-top: 10px;
  }
  .search { min-width: 0; padding-right: 5px; color: var(--secondary); }
  .search input {
    flex: 1;
    appearance: none;
    padding: 0;
    border: none;
    background: transparent;
    outline: none;
    height: 100%;
  }
  .search button, kbd {
    background: #242733;
    border: 1px solid var(--control-border);
    border-radius: 5px;
    color: #c3cce0;
    height: 22px;
    padding: 0 6px;
  }
  .search kbd { padding: 0; height: auto; border: none; background: transparent; }
  input::placeholder { color: var(--text-muted); opacity: 1; }
  .filters:not([hidden]) { grid-template-columns: repeat(2, minmax(0, 1fr)) auto auto auto; }
  .filters label { display: flex; align-items: center; gap: 6px; color: var(--secondary); }
  .filters input[type="date"] { width: 126px; padding: 0 6px; font-size: 12px; }
  .filters .icon { width: var(--control-height); height: var(--control-height); }
  .select { position: relative; min-width: 0; }
  select { appearance: none; padding-right: 30px; text-overflow: ellipsis; cursor: pointer; }
  .select :global(svg) {
    position: absolute;
    right: 10px;
    top: 50%;
    transform: translateY(-50%);
    pointer-events: none;
    color: #c3cce0;
  }
  small, .count { color: var(--secondary); font-size: 12px; }
  .tools { margin: 8px 0 12px; gap: 3px; }
  .tools button, .icon, summary {
    background: transparent;
    border: 1px solid transparent;
    color: #bdc6d9;
    font-size: 12px;
    padding: 0 9px;
    height: 30px;
  }
  .count { margin-left: auto; }
  .details-panel {
    display: grid;
    gap: 16px;
    background: #1a1c26;
    border: 1px solid var(--control-border);
    border-radius: 12px;
    padding: 16px;
    margin-bottom: 16px;
  }
  .details-panel form input { flex: 1; }
  .settings-form fieldset {
    display: grid;
    align-items: start;
    min-width: 0;
    margin: 0;
    border: none;
    padding: 0;
  }
  .preferences { grid-template-columns: repeat(2, minmax(0,1fr)); gap: 20px; }
  .switches, .excluded, .settings-form label { display: grid; gap: 7px; }
  .settings-form label { color: #e2e8f0; font-weight: 500; }
  .switches label {
    grid-template-columns: 1fr auto;
    align-items: center;
    cursor: pointer;
    min-height: 24px;
  }
  .switches small { display: block; margin: 4px 36px 0 0; }
  .switches > label { padding-top: 10px; border-top: 1px solid var(--border-glass); }
  input[role="switch"] {
    appearance: none;
    cursor: pointer;
    width: 32px;
    height: 19px;
    border-radius: var(--radius-full);
    background: #51586a;
    padding: 3px;
  }
  input[role="switch"]::before {
    content: "";
    display: block;
    width: 13px;
    height: 13px;
    border-radius: 50%;
    background: white;
    transition: transform .12s;
  }
  input[role="switch"]:checked { background: var(--control-accent); }
  input[role="switch"]:checked::before { transform: translateX(13px); }
  .settings-form .retention {
    grid-template-columns: repeat(3, minmax(0,1fr));
    gap: 12px;
    align-items: end;
    padding-top: 14px;
    border-top: 1px solid var(--border-glass);
  }
  footer { gap: 24px; }
  button.primary { background: var(--control-accent); border: 0; color: white; font-weight: 600; }
  button.primary:hover:not(:disabled) { background: #665fea; }
  .shortcuts { gap: 8px; }
  .shortcuts p { margin: 0; }
  .shortcuts kbd { display: inline-grid; place-items: center; min-width: 48px; margin-right: 6px; }
  @container (max-width: 775px) {
    .filters:not([hidden]) { grid-template-columns: 1fr 1fr auto; }
    .filters .icon { grid-area: 1 / 3; }
    .filters label { justify-content: space-between; }
    .filters input[type="date"] { width: 64%; }
  }
  @container (max-width: 590px) {
    .search-row { grid-template-columns: repeat(3, minmax(0,1fr)); }
    .search { grid-column: 1 / -1; }
    .preferences, .settings-form .retention { grid-template-columns: 1fr; }
    footer { flex-wrap: wrap; gap: 10px; }
  }
  .history-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 12px; }
  .history-card {
    min-width: 0;
    border: 1px solid var(--border, #394052);
    border-radius: 10px;
    background: var(--bg-card, #1a1c28);
  }
  .thumb-button { display: block; height: auto; width: 100%; padding: 0; border: 0; border-radius: 9px 9px 0 0; overflow: hidden; }
  .card-info { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 6px; padding: 8px; }
  .file { grid-column: 1 / -1; min-width: 0; }
  .file > * { display: block; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .filename { font-size: 12px; }
  .icon { width: 28px; padding: 0; }
  .card-options { grid-area: 2 / 1; justify-self: start; }
  .card-options[open] { grid-column: 1 / -1; width: 100%; }
  .card-options[open] summary { margin-bottom: 6px; }
  .card-options summary { padding: 0 5px; white-space: nowrap; }
  .actions { gap: 1px; grid-area: 2 / 2; align-self: start; position: relative; }
  summary {
    cursor: pointer;
    list-style: none;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border-radius: var(--control-radius);
  }
  summary::-webkit-details-marker { display: none; }
  details[open] summary :global(svg) { transform: rotate(180deg); }
  .card-options label { display: flex; gap: 6px; align-items: center; accent-color: var(--control-accent); }
  .card-options button { margin: 4px 0; }
  .card-options fieldset { display: grid; border: 1px solid var(--border, #394052); margin: 4px 0; }
  legend { color: var(--text-muted, #94a3b8); font-size: 12px; }
  .danger { color: #fca5a5; }
  .more { margin: 12px 0; }
  .empty { display: grid; justify-items: center; color: var(--text-muted, #94a3b8); padding: 40px 8px; border: 1px dashed var(--border, #394052); border-radius: 8px; }
  dialog { width: min(32rem, 85vw); background: var(--bg-card, #1a1c28); color: var(--text-main, #f8fafc); border: 1px solid var(--border, #394052); border-radius: 12px; padding: 16px; }
  dialog::backdrop { background: #070a12b3; }
  .dialog-header .search { flex: 1; }
  .dialog-header { margin-bottom: 10px; }
  .palette-results { display: grid; gap: 4px; max-height: 42vh; overflow: auto; margin-bottom: 8px; }
  .palette-result[data-selected="true"] { border-color: #818cf8; }
  .preview { width: min(70rem, 88vw); }
  .preview img { display: block; width: 100%; max-height: 70vh; object-fit: contain; margin: 10px 0; }
  kbd { font: inherit; font-size: 11px; }
</style>
