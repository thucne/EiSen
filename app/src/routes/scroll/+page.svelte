<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { lang } from "$lib/i18n";
  let busy = $state(false);
  let height = $state(0);
  let message = $state("");
  const vi = $derived($lang === "vi");
  async function act(finish: boolean) {
    if (busy) return;
    busy = true;
    message = "";
    try {
      if (finish) await invoke("cmd_scroll_finish");
      else height = await invoke<number>("cmd_scroll_step");
    } catch (error) {
      const errors: Record<string, string> = {
        editor: vi ? "Đóng trình sửa đang mở rồi bấm Hoàn tất lần nữa." : "Close the existing editor, then click Finish again.",
        same: vi ? "Ảnh chưa thay đổi. Hãy cuộn xuống." : "No change. Scroll down first.",
        overlap: vi ? "Không khớp. Cuộn ngược lên một chút." : "No clear overlap. Scroll back up a little.",
        size: vi ? "Kích thước màn hình đã thay đổi." : "Display layout changed.",
        limit: vi ? "Đã đạt giới hạn. Hãy hoàn tất ảnh." : "Image limit reached. Finish to edit."
      };
      message = errors[String(error)] ?? String(error);
    } finally { busy = false; }
  }
</script>
<main>
  <p role="status">{message || (vi ? "Cuộn xuống nửa vùng chọn rồi thêm khung." : "Scroll down half the selection, then add a frame.")}</p>
  <div>
    <button disabled={busy} onclick={() => getCurrentWindow().close()}>{vi ? "Hủy" : "Cancel"}</button>
    <span>{height ? height + " px" : ""}</span>
    <button disabled={busy} onclick={() => act(false)}>{busy ? "…" : vi ? "+ Thêm khung" : "+ Add frame"}</button>
    <button class="btn-primary" disabled={busy} onclick={() => act(true)}>{vi ? "Hoàn tất" : "Finish"}</button>
  </div>
</main>
<style>
  main { padding: 15px 18px; background: #171921; color: #f6f6fa; min-height: 100vh; font-size: 13px; }
  p { margin: 0 0 13px; line-height: 20px; }
  div { display: flex; align-items: center; gap: 10px; }
  span { flex: 1; opacity: .75; }
  button:not(.btn-primary) { background: #fff1; border: 1px solid #fff2; border-radius: 8px; padding: 8px 10px; color: inherit; }
</style>
