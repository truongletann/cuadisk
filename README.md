<p>
  <img src="src-tauri/icons/icon.png" alt="cuadisk logo" width="64" height="64" />
</p>

# cuadisk

Ứng dụng phân tích dung lượng ổ đĩa siêu nhanh và dọn rác build dev cho Windows 10/11 — một file `cuadisk.exe` duy nhất (~8.7 MB, Rust + Tauri v2, 100% offline, không dịch vụ nền, không thu phí).

- Trang giới thiệu: https://core47.xyz/tools/cuadisk
- Nền tảng: Windows 10/11 (x64)

## Tính năng chính

- **Dual Scanner Engine:**
  - **NTFS MFT Reader (Admin):** đọc trực tiếp Master File Table trên ổ NTFS cục bộ chỉ trong vài giây, hỗ trợ deduplicate hardlink theo FRN và gộp metadata hệ thống vào `[NTFS Metadata]`.
  - **Multi-threaded Win32 Walker:** tự động dùng khi chạy quyền thường hoặc quét thư mục con, FAT32/exFAT/ReFS, SMB/UNC network share; hỗ trợ long path (`\\?\`), bỏ qua vòng lặp junction/symlink và không tính file OneDrive cloud-only vào `Allocated`.
  - **Multi-Tab & Combined Scan:** mở nhiều tab quét độc lập hoặc gộp nhiều ổ đĩa/thư mục vào một tab `[Combined]`, kèm tự động lưu Auto-Baseline để so sánh tăng/giảm (`Δ Size`).
- **Quét máy chủ Linux từ xa qua SSH (Agentless OpenSSH):**
  - Không cài agent lên server: kết nối thẳng qua Windows OpenSSH, tự đọc `~/.ssh/config`, hỗ trợ dán lệnh `ssh -i <key> user@host` và lưu máy chủ cục bộ (`Saved Servers`).
  - Khóa bảo vệ **Read-Only** mặc định chống xóa nhầm, mở **SSH Terminal** trực tiếp tới thư mục, và **Linux Server Bloat Inspector** (Docker, Journald, APT/DNF, `/var/log`, `/tmp`, `~/.cache`).
- **Giao diện Windows 11 Modern Fluent (Dark / Light):**
  - **Cây thư mục ảo hóa:** thanh tỷ lệ vàng trực quan kiểu TreeSize, chấm cảnh báo an toàn 3 mức (`Safe` / `Review` / `System`), tùy chỉnh cột và mật độ dòng (`Compact` / `Comfortable`).
  - **10 chế độ phân tích:** `Details`, `File View`, `Charts` (**Sunburst** 3 vòng kiểu DaisyDisk + **Treemap** tương tác 60fps), `Extensions`, `Age of Files`, `Users`, `Search`, `Duplicates` (BLAKE3 3 bước + NTFS Hardlink Deduplicate), `Dev Sweeper`, và `Windows Bloat`.
  - **Cleanup Collector (Giỏ dọn dẹp):** kéo thả hoặc gom tệp/thư mục nặng từ mọi tab vào khay chờ phía dưới, tự chống tính trùng thư mục cha-con, bảo vệ file OneDrive cloud-only và dọn sạch trong 1 lượt.
- **Dev Sweeper & Windows Bloat Inspector:**
  - **Dev Sweeper:** tự nhận diện `node_modules`, `target/`, `.wrangler`, `.turbo`, `.next`, `.nuxt`, `.svelte-kit`, `.venv`, `__pycache__`, `.gradle`, `bin`/`obj`, `dist`/`build` theo project marker và tuổi mã nguồn thực tế, kèm Global Dev Caches.
  - **Windows Bloat Inspector:** kiểm tra chỉ đọc `hiberfil.sys`, `pagefile.sys`, `swapfile.sys`, `$Recycle.Bin`, `%TEMP%`, `Windows\Temp`, `SoftwareDistribution\Download`, `WinSxS`, và WSL2/Docker `.vhdx`.
- **Thao tác tệp hàng loạt, Export & Snapshot:**
  - Xóa Recycle Bin (`Del`), xóa vĩnh viễn có hộp thoại xác nhận (`Shift+Del`), Move / Copy / nén `.zip`.
  - Export **CSV (UTF-8 BOM)**, **WizTree CSV**, **JSON**, **HTML Report**, **Clipboard TSV**, Import CSV và lưu/so sánh Snapshot `.cdsnap` (nén zstd).
- **Portable Mode & Explorer Context Menu:**
  - Đặt file rỗng `cuadisk.portable` cạnh `cuadisk.exe` để lưu `settings.json` ngay cạnh file chạy (mặc định lưu tại `%APPDATA%\cuadisk\settings.json`).
  - Bật/tắt `"Scan with cuadisk"` trong menu chuột phải Windows Explorer (`HKCU\Software\Classes`, không cần Admin).

## Cài đặt & sử dụng

### 1. Bộ cài Windows chuẩn (Khuyên dùng)
Tải **[cuadisk-setup.exe](https://github.com/truongletann/cuadisk/releases/latest/download/cuadisk-setup.exe)**, bấm đúp để cài vào máy (tự tạo lối tắt Start Menu và hiện trong **Settings → Installed Apps** để gỡ sạch 1 bấm, không cần quyền Admin).

### 2. Bản Portable (chạy ngay, không cài đặt)
Tải **[cuadisk-portable.zip](https://github.com/truongletann/cuadisk/releases/latest/download/cuadisk-portable.zip)**, giải nén và chạy `cuadisk.exe` ngay (đã kèm sẵn file `cuadisk.portable` để lưu toàn bộ cấu hình ngay trong thư mục giải nén).

### 3. Cài nhanh qua PowerShell (hoặc `core47.xyz/tools/setup`)
```powershell
irm https://raw.githubusercontent.com/truongletann/cuadisk/main/scripts/install.ps1 | iex
```

### Sử dụng qua CLI
```powershell
cuadisk D:\Projects
cuadisk C:\ D:\
cuadisk --scan D:\Projects --export-json report.json --exclude node_modules --exclude "*.tmp"
cuadisk --scan D:\ --export-csv out.csv --export-html report.html --save-snapshot baseline.cdsnap
```

### Phím tắt
- `Ctrl+F`: focus Live Tree Filter
- `Alt+↑`: lên thư mục cha
- `F5`: quét lại tab hiện tại
- `Ctrl+,`: mở Settings
- `Del` / `Shift+Del`: xóa Recycle Bin / xóa vĩnh viễn

## Build từ mã nguồn

Yêu cầu: Windows 10/11, Rust toolchain (`stable-x86_64-pc-windows-msvc`), và Node.js (`v20+`).

```powershell
npm install
cargo test --workspace
npm test
npm run build
cargo build --release -p cuadisk
```

Tệp thực thi đơn lẻ được tạo tại `target\release\cuadisk.exe`.
