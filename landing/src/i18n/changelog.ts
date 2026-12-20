import { releaseMetadata } from "./release";

export interface ChangelogEntry {
  version: string;
  date: string;
  platform: string;
  en: string[];
  vi: string[];
}

/** Summaries of the GitHub Releases, which stay the source for full notes and checksums. */
export const changelog: ChangelogEntry[] = [
  {
    version: releaseMetadata.mac.version,
    date: '2026-12-20',
    platform: releaseMetadata.windowsStore.version === releaseMetadata.mac.version
      ? `macOS, Windows (Microsoft Store v${releaseMetadata.windowsStore.version} & direct .exe)`
      : `macOS, Windows (direct .exe v${releaseMetadata.windowsDirect.version}; Microsoft Store v${releaseMetadata.windowsStore.version})`,
    en: [
      'Restored Cmd/Ctrl+C quick copy (and native WKWebView copy events plus Cmd/Ctrl+S) directly on active capture selections while preserving normal copy inside quick-text inputs.',
      'Simplified the default capture overlay toolbar from 16 to 8 controls; quick annotation tools expand on demand or automatically when pressing A, R, K, T, or H.',
      'Refined the Editor header and toolbar: grouped tools with uniform icons, centered the canvas viewport, highlighted Copy, moved Copy & Save (Cmd/Ctrl+Shift+C) into the Save dropdown, and raised header stacking order so the dropdown stays above canvas controls.',
      'Polished the Capture Library and Hub: collapsed advanced filters with an active-filter count badge, replaced settings checkboxes with switches, preserved unsaved drafts across panel switches, fixed timer menu Escape and arrow navigation, displayed full filenames on cards, and unified control styling.',
    ],
    vi: [
      'Khôi phục Cmd/Ctrl+C để sao chép nhanh (cùng sự kiện copy gốc trên WKWebView và Cmd/Ctrl+S) ngay khi đang chọn vùng chụp, đồng thời giữ nguyên sao chép chữ bình thường trong ô nhập văn bản.',
      'Rút gọn thanh công cụ overlay mặc định từ 16 xuống 8 nút; các công cụ chú thích nhanh mở ra khi cần hoặc tự mở khi nhấn A, R, K, T, H.',
      'Tinh chỉnh Editor: phân nhóm công cụ với icon đồng bộ, căn giữa khung ảnh, làm nổi bật nút Sao chép, đưa Sao chép & Lưu (Cmd/Ctrl+Shift+C) vào menu cạnh nút Lưu và nâng z-index thanh tiêu đề để menu luôn hiển thị trên các nút của canvas.',
      'Hoàn thiện Thư viện ảnh chụp và Hub: thu gọn bộ lọc nâng cao kèm số điều kiện đang áp dụng, thay ô chọn bằng công tắc, giữ bản nháp cài đặt khi chuyển tab, sửa Esc và phím mũi tên cho menu hẹn giờ, hiển thị đầy đủ tên tệp trên thẻ ảnh và đồng bộ kiểu nút.',
    ],
  },
  {
    version: '2.0.0',
    date: '2026-12-20',
    platform: 'macOS, Windows (Microsoft Store v2.0.0 & direct .exe)',
    en: [
      'Upgraded History into a local Capture Library (default 500 items, configurable up to 5,000; pinned items exempt from retention) with Cmd/Ctrl+K quick search, Collections, Favorites, date and source-app filters, image import (button, paste, drag-and-drop), Pause history, Excluded apps, Remove from Library vs. Move to Trash, and optional managed clipboard copies (off by default, never OCR-indexed).',
      'Added optional on-device background OCR indexing (off by default; accent-insensitive local SQLite FTS5 index deleted when turned off) and interactive OCR+ with clickable text and local QR code bounding boxes, Text/Code/TSV Table formatting, and regex-assisted sensitive-line pre-selection for one-click Redact.',
      'Added quick overlay annotations (A Arrow, R Rectangle, K Redact, T Text, H Highlight) with Undo/Redo, Window Picker (W) with Transparency/Trim title bar (plus Shadow on macOS), and a 3/5/10-second capture timer plus customizable {date}/{time} filename templates.',
      'Added always-on-top Pins (from overlay P or macOS preview) with proportional resize, opacity, pass-clicks, and tray "Restore pinned windows", plus explicit manual frame-by-frame Scrolling capture (up to 32,768 px / 48 MP; no auto-scroll).',
      'Added Editor Appearance background framing (Gradient, Solid, or Image with padding, rounded corners, shadow, aspect ratio, named presets, Keep editor open) and wheel/pinch zoom (10%–500%), plus direct macOS DMG and unsigned Windows NSIS v2.0.0 builds.',
    ],
    vi: [
      'Nâng cấp Lịch sử thành Thư viện ảnh chụp cục bộ (mặc định 500 mục, tối đa 5.000; mục đã ghim được miễn giới hạn lưu giữ) với tìm kiếm nhanh Cmd/Ctrl+K, Bộ sưu tập, Yêu thích, lọc theo ngày và ứng dụng nguồn, nhập ảnh (nút chọn, dán, kéo thả), Tạm dừng ghi lịch sử, Ứng dụng loại trừ, Gỡ khỏi thư viện hoặc Chuyển vào Thùng rác, và tùy chọn lưu bản sao bảng tạm (tắt mặc định, không lập chỉ mục OCR).',
      'Thêm tùy chọn lập chỉ mục OCR cục bộ cho ảnh đã lưu (tắt mặc định; chỉ mục SQLite FTS5 bỏ dấu tiếng Việt được xóa ngay khi tắt) và bảng OCR+ tương tác hiển thị khung chữ và mã QR tại chỗ, xuất dạng Văn bản / Code / Bảng TSV, cùng gợi ý chọn sẵn các dòng có khả năng nhạy cảm để Che đặc chỉ với một bấm.',
      'Bổ sung chú thích nhanh ngay trên overlay (A Mũi tên, R Hình chữ nhật, K Che, T Chữ, H Tô sáng) có Hoàn tác/Làm lại, Chọn cửa sổ (W) với Nền trong suốt/Cắt thanh tiêu đề (và Bóng trên macOS), hẹn giờ chụp 3/5/10 giây và mẫu tên tệp {date}/{time}.',
      'Thêm Ảnh ghim luôn nổi trên màn hình (từ overlay phím P hoặc ảnh xem trước macOS) hỗ trợ kéo, đổi kích thước, độ mờ, cho nhấp xuyên và khôi phục từ khay hệ thống, cùng Chụp cuộn thủ công từng khung (+ Thêm khung, tối đa 32.768 px / 48 MP, không tự cuộn).',
      'Thêm Giao diện ảnh (Appearance) trong trình sửa với nền Chuyển màu/Màu đơn/Hình ảnh, khoảng đệm, bo góc, bóng, tỷ lệ khung, mẫu lưu sẵn, giữ trình sửa mở sau khi xuất và thu phóng 10%–500%; phát hành DMG macOS và NSIS Windows chưa ký số v2.0.0.',
    ],
  },
  {
    version: '1.2.1',
    date: '2026-12-09',
    platform: 'macOS, Windows (Microsoft Store v1.2.1 & direct .exe)',
    en: [
      'Fixed multi-monitor capture overlay cross-talk by targeting per-window Tauri lifecycle listeners (WebviewWindow) with targetLabel verification, preventing secondary display images and coordinates from overwriting the primary overlay.',
      'Cleared sibling overlay imagery and selection state via overlay-reset when committing or cancelling from another screen, and aligned remaining commit/reopen overlay pool handling.',
    ],
    vi: [
      'Sửa lỗi chồng chéo giữa các overlay đa màn hình bằng cách định tuyến đúng listener theo từng cửa sổ (WebviewWindow) và kiểm tra targetLabel, giúp màn hình chính không bị ghi đè ảnh chụp hay sai tọa độ/DPI của màn hình phụ.',
      'Tự động xóa ảnh nền và khung chọn trên các màn hình còn lại thông qua overlay-reset khi hoàn tất hoặc hủy chụp, đồng thời đồng bộ xử lý pool overlay khi mở lại hoặc gặp lỗi.',
    ],
  },
  {
    version: '1.2.0',
    date: '2026-12-09',
    platform: 'macOS, Windows (direct .exe v1.2.0)',
    en: [
      'Added multi-monitor spanning capture across macOS and Windows: drag, resize, or pan selections across multiple displays (including mixed Retina and standard-DPI screens) with single-screen fast-path cropping and transparent-gap compositing.',
      'Added customizable Redact fills (Solid, Stripes, Crosshatch, Mosaic) and a dedicated redaction color picker with Eyedropper support.',
      'Added a signed in-app updater (latest.json) for direct macOS DMG and Windows NSIS builds with optional daily background checks and manual check from the tray or Settings, while keeping Microsoft Store MSIX builds isolated.',
    ],
    vi: [
      'Hỗ trợ chụp kéo xuyên nhiều màn hình trên macOS và Windows: kéo chọn, đổi kích thước và di chuyển khung chụp qua nhiều màn hình (kể cả hỗn hợp Retina 2x và màn hình 1x) với crop từng màn hình hoặc ghép ảnh trong suốt ở vùng trống.',
      'Nâng cấp công cụ Che (Redact) cho phép chọn 4 mẫu che kín 100% (Đặc, Sọc chéo, Caro, Mosaic) và màu che riêng kèm ống nhỏ mắt hút màu.',
      'Bổ sung trình kiểm tra và cài đặt cập nhật có chữ ký (latest.json) ngay trong app cho bản tải trực tiếp macOS DMG và Windows NSIS (tách hoàn toàn khỏi bản Microsoft Store MSIX).',
    ],
  },
  {
    version: '1.1.5',
    date: '2026-12-09',
    platform: 'macOS, Windows (Microsoft Store v1.1.5 & direct .exe)',
    en: [
      'Fixed repeat floating-preview drag on macOS by synthesizing the missing mouse-up reset after a cancelled native file drag so subsequent drags start smoothly instead of opening the editor.',
      'Ignored Cmd + Q globally on macOS (while keeping Close Window on Cmd + W and Quit in the menu bar tray) to prevent accidental termination while capturing, dragging, or editing.',
      'Fixed transparent and offset window rendering on Windows by using solid dark surfaces on the decorated hub and editor windows, unifying main window creation, and setting editor position before size.',
    ],
    vi: [
      'Sửa lỗi kéo ảnh xem trước lần thứ hai trên macOS bị mở nhầm trình sửa bằng cách gửi lại sự kiện nhả chuột cho WebKit sau khi hủy thao tác kéo thả.',
      'Vô hiệu hóa phím tắt Cmd + Q trên macOS (vẫn giữ đóng cửa sổ với Cmd + W và thoát ứng dụng qua menu Tray) để tránh tắt nhầm EiSen khi đang chụp, kéo ảnh hoặc chỉnh sửa.',
      'Khắc phục triệt để lỗi cửa sổ trong suốt và lệch bố cục trên Windows bằng nền tối đặc cho cửa sổ chính và trình chỉnh sửa, thống nhất khởi tạo cửa sổ chính và đặt vị trí trước kích thước cho editor.',
    ],
  },
  {
    version: '1.1.4',
    date: '2026-12-08',
    platform: 'macOS, Windows (Microsoft Store v1.1.4 & direct .exe)',
    en: [
      'Framed the floating capture preview card with uniform 6 px padding, concentric rounded corners, a crisp 1 px image hairline, and a soft outer shadow so light and dark captures stay balanced.',
      'Improved Windows compatibility: forced dark Mica + dark backdrop fallback for Windows 10/11 Light mode legibility, fixed File Explorer "Show in folder" for canonicalized paths, added monitor fallback for feedback toasts, and showed Ctrl shortcut labels on Windows.',
    ],
    vi: [
      'Tinh chỉnh khung thẻ xem trước nổi sau khi chụp với khoảng đệm đều 6 px 4 cạnh, bo góc đồng tâm, đường viền hairline ôm sát ảnh và bóng đổ mềm tự nhiên trên cả nền sáng lẫn nền tối.',
      'Khắc phục lỗi trên Windows: ép nền Mica tối và lớp phủ tối cho Windows 10/11 Light mode dễ đọc, sửa nút Mở thư mục trong File Explorer, bổ sung màn hình dự phòng cho thông báo và hiển thị nhãn phím tắt Ctrl đúng chuẩn Windows.',
    ],
  },
  {
    version: '1.1.3',
    date: '2026-11-22',
    platform: 'macOS',
    en: [
      'Dragging the floating capture preview on Mac now moves the entire preview card frame smoothly with the cursor, gliding back if released or fading out on drop.',
      'macOS Dock & Recent Applications stay hidden from initial launch by configuring Accessory activation policy before the event loop starts.',
    ],
    vi: [
      'Kéo-thả ảnh xem trước nổi trên Mac giờ di chuyển nguyên cả khung preview theo con trỏ thay vì bóng mờ mặc định, tự trượt về góc nếu buông ra hoặc mờ dần khi thả vào ứng dụng khác.',
      'Sửa lỗi icon EiSen còn xuất hiện ở mục Mở gần đây trên Dock macOS bằng cách thiết lập chế độ chạy nền Accessory trước khi khởi chạy event loop.',
    ],
  },
  {
    version: '1.1.1',
    date: '2026-11-22',
    platform: 'macOS, Windows (Microsoft Store v1.1.1)',
    en: [
      'Floating preview swipe-to-dismiss on Mac now follows your pointer or two-finger trackpad motion 1:1 and springs back if released early.',
      'Diagonal and upward drags on the floating preview start file drag-and-drop reliably, animating back to the preview if released without dropping.',
    ],
    vi: [
      'Thao tác quẹt ngang để đóng ảnh xem trước trên Mac giờ đi theo chuyển động chuột hoặc hai ngón tay 1:1 và tự bật về vị trí cũ nếu buông sớm.',
      'Kéo chéo hoặc kéo lên để kéo-thả file ảnh xem trước sang ứng dụng khác mượt mà hơn, tự quay lại khung xem trước nếu thả ra ngoài.',
    ],
  },
  {
    version: '1.1.0',
    date: '2026-11-22',
    platform: 'macOS',
    en: [
      'The editor waits for the image to load and offers fit-to-view and 100% zoom.',
      'Dismiss the floating preview on Mac with a continuous two-finger horizontal swipe. Click to edit and drag to share still work.',
      'Redact stays opaque with overlapping blur, and OCR uses the image and crop shown in the editor.',
      'Concurrent saves choose separate filenames, and History keeps captures on temporarily unavailable drives.',
    ],
    vi: [
      'Trình sửa đợi ảnh tải xong và hỗ trợ chế độ vừa khung xem hoặc thu phóng 100%.',
      'Vuốt ngang hai ngón để đóng ảnh xem trước trên Mac. Bấm để sửa hoặc kéo file sang ứng dụng khác.',
      'Vùng Che đặc vẫn giữ kín ảnh khi chồng với Làm mờ. OCR dùng đúng ảnh và vùng cắt trong trình sửa.',
      'Các lượt lưu đồng thời dùng tên file riêng. Lịch sử giữ mục trên ổ đĩa tạm thời không truy cập được.',
    ],
  },
  {
    version: '1.0.2',
    date: '2026-11-06',
    platform: 'macOS, Windows (Microsoft Store v1.0.2 and direct download)',
    en: [
      'Swipe right to dismiss the floating capture preview, or two-finger swipe right on the trackpad.',
      'Reduced floating preview auto-dismiss delay to 1.5 seconds, with customizable duration (1.5s, 3s, 5s, 8s) in Settings.',
      'Dragging the thumbnail out to other apps continues to work seamlessly.',
    ],
    vi: [
      'Quẹt sang phải để tắt nhanh ảnh chụp xem trước nổi, hoặc vuốt 2 ngón sang phải trên trackpad.',
      'Giảm thời gian hiển thị tự tắt của ảnh xem trước xuống 1.5 giây, có thể điều chỉnh trong Cài đặt (1.5s, 3s, 5s, 8s).',
      'Kéo thả ảnh xem trước sang các ứng dụng khác vẫn hoạt động mượt mà.',
    ],
  },
  {
    version: '1.0.1',
    date: '2026-11-06',
    platform: 'macOS, Windows (Microsoft Store v1.0.1 and direct download)',
    en: [
      'History keeps up to 50 saved captures across relaunches and refreshes when the hub opens or EiSen saves a capture.',
      'On the first launch after upgrading, EiSen imports up to 50 newest EiSen_*.png files from the configured save folder.',
      'Removing an item from History hides it from the gallery but leaves its PNG on disk.',
    ],
    vi: [
      'Lịch sử giữ tối đa 50 ảnh đã lưu sau khi khởi động lại; được cập nhật khi mở trang chính hoặc khi EiSen lưu ảnh.',
      'Trong lần mở đầu tiên sau khi nâng cấp, EiSen nhập tối đa 50 file EiSen_*.png mới nhất từ thư mục lưu đã chọn.',
      'Xóa một mục khỏi Lịch sử chỉ ẩn mục đó khỏi thư viện, file PNG vẫn ở trên đĩa.',
    ],
  },
  {
    version: '1.0.0',
    date: '2026-11-03',
    platform: 'Windows',
    en: [
      'In the Microsoft Store, built from the same code as the Mac release.',
      'Adds Redact and Crop in the editor. The floating thumbnail and capture previous region are Mac only.',
      "Built and packaged automatically, and it hasn't been run on a real Windows PC yet, so it may have bugs.",
    ],
    vi: [
      'Có trên Microsoft Store, build từ cùng mã nguồn với bản Mac.',
      'Thêm Che đặc và Cắt ảnh trong trình sửa. Ảnh xem trước nổi và chụp lại vùng trước chỉ có trên Mac.',
      'Được build và đóng gói tự động, chưa được chạy thử trên máy Windows thật, nên có thể còn lỗi.',
    ],
  },
  {
    version: '1.0.0',
    date: '2026-11-03',
    platform: 'macOS',
    en: [
      'Redact: a solid block that replaces sensitive pixels in the exported image.',
      'Crop in the editor: non-destructive, with handles, and undo brings the previous bounds back.',
      'Capture previous region with Ctrl+Shift+2 or the tray menu.',
      'Floating thumbnail after each capture: click to edit or drag into another app.',
      'Faster capture on macOS 14 and later: about 120 ms from trigger to frozen screen, down from about 190 ms, on an M3 Pro.',
      'OCR reads Japanese and Korean. In the editor it reads only what you would export.',
    ],
    vi: [
      'Che đặc: một khối kín thay các pixel nhạy cảm trong ảnh xuất ra.',
      'Cắt ảnh trong trình sửa: không phá ảnh gốc, có tay kéo, hoàn tác sẽ trả lại khung cũ.',
      'Chụp lại vùng trước bằng Ctrl+Shift+2 hoặc menu trên khay.',
      'Ảnh xem trước nổi sau mỗi lần chụp: bấm để sửa hoặc kéo vào ứng dụng khác.',
      'Chụp nhanh hơn từ macOS 14: khoảng 120 ms từ lúc kích hoạt tới khi màn hình đóng băng, so với khoảng 190 ms trước đây, đo trên M3 Pro.',
      'OCR đọc được tiếng Nhật và tiếng Hàn. Trong trình sửa, OCR chỉ đọc phần bạn sẽ xuất ra.',
    ],
  },
  {
    version: '0.2.8',
    date: '2026-10-25',
    platform: 'macOS',
    en: [
      'Pen, pen arrow, and highlighter strokes filter hand tremor and render as smooth curves.',
      'New Pen smoothing setting: Off, Medium, or High.',
    ],
    vi: [
      'Nét bút, bút mũi tên và tô sáng được lọc rung tay và vẽ thành đường cong mượt.',
      'Thêm cài đặt Làm mượt nét bút: Tắt, Vừa hoặc Cao.',
    ],
  },
  {
    version: '0.2.7',
    date: '2026-10-23',
    platform: 'macOS',
    en: [
      'Copy, Save, and successful OCR close the selection overlay right away.',
      'The size badge shows real pixels on Retina displays.',
      'A new capture can start while the editor is open, without replacing the open file.',
    ],
    vi: [
      'Sao chép, Lưu và OCR thành công sẽ đóng lớp chọn vùng ngay.',
      'Nhãn kích thước hiển thị đúng số pixel thật trên màn hình Retina.',
      'Có thể chụp mới khi trình sửa đang mở mà không thay file đang mở.',
    ],
  },
  {
    version: '0.2.6',
    date: '2026-09-23',
    platform: 'macOS, Windows',
    en: [
      'Windows capture placement uses physical monitor coordinates, for mixed-DPI and negative-origin layouts.',
      'Windows save location handles redirected Desktop folders.',
      'Overlay failures cancel the capture cleanly, so a later capture can proceed.',
    ],
    vi: [
      'Vị trí chụp trên Windows dùng tọa độ vật lý của màn hình, phù hợp với cấu hình nhiều DPI và tọa độ âm.',
      'Thư mục lưu trên Windows hỗ trợ thư mục Desktop được chuyển hướng.',
      'Khi lớp chọn vùng gặp lỗi, lần chụp được hủy gọn để lần sau vẫn chụp được.',
    ],
  },
  {
    version: '0.2.5',
    date: '2026-09-18',
    platform: 'macOS, Windows',
    en: [
      'The Microsoft Store listing is live and is the recommended Windows install.',
      'On Windows, EiSen prefers PrintScreen and switches to Ctrl + Shift + 5 when another app owns it.',
      'Every downloadable file has a matching SHA-256 sidecar.',
    ],
    vi: [
      'EiSen đã có trên Microsoft Store, đây là cách cài được khuyên dùng trên Windows.',
      'Trên Windows, EiSen ưu tiên PrintScreen và chuyển sang Ctrl + Shift + 5 khi ứng dụng khác đã chiếm phím này.',
      'Mọi file tải về đều có file SHA-256 đi kèm.',
    ],
  },
];
