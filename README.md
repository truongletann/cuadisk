<p>
  <img src="src-tauri/icons/icon.png" alt="cuadisk logo" width="64" height="64" />
</p>

# cuadisk

Ứng dụng phân tích dung lượng ổ đĩa siêu nhanh và dọn rác build dev cho **Windows 10/11** và **macOS 13+ (Apple Silicon & Intel)** — xây dựng bằng Rust + Tauri v2, 100% offline, không dịch vụ nền, không thu phí.

- Trang giới thiệu: https://core47.xyz/tools/cuadisk
- Nền tảng: Windows 10/11 (x64) · macOS 13+ (Apple Silicon `aarch64` & Intel `x86_64`)

## Tính năng chính

- **Native Cross-Platform Scanner Engine:**
  - **Windows — NTFS MFT Reader (Admin):** đọc trực tiếp Master File Table trên ổ NTFS cục bộ chỉ trong vài giây, hỗ trợ deduplicate hardlink theo FRN và gộp metadata hệ thống vào `[NTFS Metadata]`.
  - **Windows — Multi-threaded Win32 Walker:** tự động dùng khi chạy quyền thường hoặc quét thư mục con, FAT32/exFAT/ReFS, SMB/UNC network share; hỗ trợ long path (`\\?\`), bỏ qua vòng lặp junction/symlink và không tính file OneDrive cloud-only vào `Allocated`.
  - **macOS — APFS `getattrlistbulk` Scanner:** duyệt thư mục song song tốc độ cao qua syscall `getattrlistbulk`, tự chống đếm trùng APFS firmlink (`/System/Volumes/Data`), nhận diện file iCloud dataless (`SF_DATALESS`) mà không kích hoạt tải xuống, deduplicate hardlink theo `(st_dev, st_ino)`, tính đúng `Allocated` (`st_blocks * 512`), và tự fallback sang POSIX walker cho ổ ngoài / mạng.
  - **Multi-Tab & Combined Scan:** mở nhiều tab quét độc lập hoặc gộp nhiều ổ đĩa/volume/thư mục vào một tab `[Combined]`, kèm tự động lưu Auto-Baseline để so sánh tăng/giảm (`Δ Size`).
- **Quét máy chủ Linux từ xa qua SSH (Agentless OpenSSH):**
  - Không cài agent lên server: kết nối thẳng qua OpenSSH trên Windows hoặc macOS, tự đọc `~/.ssh/config`, hỗ trợ dán lệnh `ssh -i <key> user@host` và lưu máy chủ cục bộ (`Saved Servers`).
  - Khóa bảo vệ **Read-Only** mặc định chống xóa nhầm, mở **SSH Terminal** trực tiếp tới thư mục, và **Linux Server Bloat Inspector** (Docker, Journald, APT/DNF, `/var/log`, `/tmp`, `~/.cache`).
- **Giao diện Native theo từng hệ điều hành (Dark / Light):**
  - **Windows:** giao diện Windows 11 Modern Fluent không viền với thanh tiêu đề tùy biến, Explorer, Recycle Bin, Properties, phím tắt `Ctrl`.
  - **macOS:** thanh tiêu đề `Overlay` hòa nhập với nút traffic lights chuẩn macOS, menu bar tối giản chuẩn `cuadisk / Edit / Window`, tích hợp Finder (`Reveal in Finder`), macOS Trash (hỗ trợ Put Back), Terminal, Get Info, Full Disk Access onboarding, phím tắt `⌘`.
  - **Cây thư mục ảo hóa & 10 chế độ phân tích:** `Details`, `File View`, `Charts` (**Sunburst** 3 vòng kiểu DaisyDisk + **Treemap** tương tác 60fps), `Extensions`, `Age of Files`, `Users`, `Search`, `Duplicates` (BLAKE3 3 bước + **NTFS Hardlink** trên Windows / **APFS `clonefile()` Copy-on-Write Clone** trên macOS), `Dev Sweeper`, và `System Bloat`.
  - **Cleanup Collector (Giỏ dọn dẹp):** kéo thả hoặc gom tệp/thư mục nặng từ mọi tab vào khay chờ phía dưới, tự chống tính trùng thư mục cha-con, bảo vệ file cloud-only (OneDrive / iCloud dataless) và dọn sạch trong 1 lượt.
- **Dev Sweeper & System Bloat Inspector:**
  - **Dev Sweeper:** tự nhận diện `node_modules`, `target/`, `.wrangler`, `.turbo`, `.next`, `.nuxt`, `.svelte-kit`, `.venv`, `__pycache__`, `.gradle`, `bin`/`obj`, `dist`/`build` theo project marker và tuổi mã nguồn thực tế, kèm Global Dev Caches cho cả Windows và macOS (`pip`, `uv`, `Homebrew`, `pnpm`, `npm`, `cargo`, `gradle`, `nuget`, `Xcode DerivedData`).
  - **Windows Bloat Inspector (read-only):** `hiberfil.sys`, `pagefile.sys`, `swapfile.sys`, `$Recycle.Bin`, `%TEMP%`, `Windows\Temp`, `SoftwareDistribution\Download`, `WinSxS`, và WSL2/Docker `.vhdx`.
  - **macOS System Bloat Inspector (read-only):** `Xcode DerivedData`, `CoreSimulator Devices`, `iOS/watchOS DeviceSupport`, **APFS Local Time Machine Snapshots**, Docker Desktop `Docker.raw`, `Homebrew Cache`, `~/Library/Caches`, `~/.Trash`, và macOS VM Swap (`/private/var/vm`).
- **Thao tác tệp hàng loạt, Export & Snapshot:**
  - Xóa vào Recycle Bin / Trash (`Del`), xóa vĩnh viễn có hộp thoại xác nhận (`Shift+Del`), Move / Copy / nén `.zip`.
  - Export **CSV (UTF-8 BOM)**, **WizTree CSV**, **JSON**, **HTML Report**, **Clipboard TSV**, Import CSV và lưu/so sánh Snapshot `.cdsnap` (nén zstd, tương thích qua lại giữa Windows và macOS).
- **Cấu hình & tích hợp hệ thống:**
  - **Windows — Portable Mode & Explorer Context Menu:** đặt file rỗng `cuadisk.portable` cạnh `cuadisk.exe` để lưu `settings.json` ngay cạnh file chạy (mặc định `%APPDATA%\cuadisk\settings.json`); bật/tắt `"Scan with cuadisk"` trong menu chuột phải Windows Explorer (`HKCU\Software\Classes`, không cần Admin).
  - **macOS — Full Disk Access & Application Support:** lưu cấu hình tại `~/Library/Application Support/cuadisk/settings.json`; hỗ trợ kiểm tra **Full Disk Access** và mở thẳng *System Settings → Privacy & Security → Full Disk Access* chỉ với 1 bấm (không bao giờ chạy GUI bằng `sudo`).

## Cài đặt & sử dụng

### Windows

#### 1. Bộ cài Windows chuẩn (Khuyên dùng)
Tải bộ cài NSIS từ **[GitHub Releases](https://github.com/truongletann/cuadisk/releases/latest)** (`cuadisk-setup.exe`), bấm đúp để cài vào máy (tự tạo lối tắt Start Menu và hiện trong **Settings → Installed Apps** để gỡ sạch 1 bấm, không cần quyền Admin).

#### 2. Bản Portable (chạy ngay, không cài đặt)
Tải **[cuadisk-portable.zip](https://github.com/truongletann/cuadisk/releases/latest/download/cuadisk-portable.zip)**, giải nén và chạy `cuadisk.exe` ngay (đã kèm sẵn file `cuadisk.portable` để lưu toàn bộ cấu hình ngay trong thư mục giải nén).

#### 3. Cài nhanh qua PowerShell (hoặc `core47.xyz/tools/setup`)
```powershell
irm https://raw.githubusercontent.com/truongletann/cuadisk/main/scripts/install.ps1 | iex
```

### macOS (13 Ventura trở lên)

1. Tải file `.dmg` phù hợp từ **[GitHub Releases](https://github.com/truongletann/cuadisk/releases/latest)**:
   - **Apple Silicon (M1 / M2 / M3 / M4):** bản `aarch64` (`*_aarch64.dmg`)
   - **Intel Mac:** bản `x86_64` (`*_x64.dmg`)
2. Mở file `.dmg` và kéo `cuadisk.app` vào thư mục `Applications`.
3. **Cấp quyền Full Disk Access (khuyến nghị):** để quét đầy đủ ổ `/` và các thư mục được bảo vệ (`~/Library/Mail`, `~/Library/Messages`, `Time Machine`, `Caches`), bấm nút **Grant Full Disk Access** ngay trong ứng dụng (hoặc vào **System Settings → Privacy & Security → Full Disk Access** và bật `cuadisk`), sau đó khởi động lại app.

### Sử dụng qua CLI

**Windows:**
```powershell
cuadisk D:\Projects
cuadisk C:\ D:\
cuadisk --scan D:\Projects --export-json report.json --exclude node_modules --exclude "*.tmp"
cuadisk --scan D:\ --export-csv out.csv --export-html report.html --save-snapshot baseline.cdsnap
```

**macOS:**
```bash
/Applications/cuadisk.app/Contents/MacOS/cuadisk ~/Projects
/Applications/cuadisk.app/Contents/MacOS/cuadisk --scan ~/Projects --export-json report.json --exclude node_modules --exclude "*.tmp"
/Applications/cuadisk.app/Contents/MacOS/cuadisk --scan / --export-csv out.csv --export-html report.html --save-snapshot baseline.cdsnap
```

### Phím tắt
- `Ctrl+F` (Windows) / `⌘F` (macOS): focus Live Tree Filter
- `Alt+↑` (Windows) / `⌥↑` (macOS): lên thư mục cha
- `F5` / `Ctrl+R` / `⌘R`: quét lại tab hiện tại
- `Ctrl+,` (Windows) / `⌘,` (macOS): mở Settings
- `Del` / `Shift+Del`: xóa vào Recycle Bin / Trash hoặc xóa vĩnh viễn

## Build từ mã nguồn

Yêu cầu chung: Rust toolchain (`1.92+`, Edition 2024) và Node.js (`v20+`).

### Kiểm thử chung (Windows / macOS / Linux)
```bash
npm ci
npm run typecheck
npm test
npm run build
cargo test --workspace --lib
```

### Build cho Windows
Yêu cầu: Windows 10/11 với MSVC toolchain (`stable-x86_64-pc-windows-msvc`).

```powershell
npm ci
# Chạy dev mode với cấu hình Windows
npx tauri dev --config src-tauri/tauri.windows.conf.json

# Build bộ cài NSIS (.exe)
npx tauri build --config src-tauri/tauri.windows.conf.json

# Hoặc build trực tiếp tệp thực thi đơn lẻ (portable)
npm run build
cargo build --release -p cuadisk
```

Tệp thực thi đơn lẻ được tạo tại `target\release\cuadisk.exe` và bộ cài NSIS tại `target\release\bundle\nsis\`.

### Build cho macOS
Yêu cầu: macOS 13+ với Xcode Command Line Tools (`xcode-select --install`).

```bash
npm ci
# Chạy dev mode với cấu hình macOS (Overlay titlebar)
npx tauri dev --config src-tauri/tauri.macos.conf.json

# Build .app và .dmg cho kiến trúc hiện tại
npx tauri build --config src-tauri/tauri.macos.conf.json

# Build theo target cụ thể (Apple Silicon hoặc Intel)
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npx tauri build --config src-tauri/tauri.macos.conf.json --target aarch64-apple-darwin
npx tauri build --config src-tauri/tauri.macos.conf.json --target x86_64-apple-darwin
```

Gói `.app` và `.dmg` được tạo tại `target/release/bundle/macos/` và `target/release/bundle/dmg/` (hoặc `target/<target>/release/bundle/`).
