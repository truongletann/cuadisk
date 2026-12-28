# cuadisk

Quét dung lượng ổ đĩa siêu nhanh và dọn rác build dev cho Windows 10/11 (thay thế TreeSize Pro + WizTree trong một tệp `.exe` gọn nhẹ, miễn phí, không dịch vụ nền).

- Trang giới thiệu: https://core47.xyz/tools/cuadisk
- Nền tảng mục tiêu: Windows 10/11 x86_64 (single-file portable `cuadisk.exe`, WebView2 tích hợp sẵn)

## Tính năng chính

- **Dual Scanner Engine:**
  - **NTFS MFT Reader (Admin):** đọc trực tiếp Master File Table trên ổ NTFS cục bộ trong vài giây, hỗ trợ deduplicate hardlink theo FRN và gộp metadata hệ thống vào `[NTFS Metadata]`.
  - **Multi-threaded Win32 Walker:** tự động dùng khi chạy quyền thường hoặc quét thư mục con, FAT32/exFAT/ReFS, SMB/UNC network share; hỗ trợ long path (`\\?\`), nhận diện junction/symlink an toàn và không tính dung lượng file OneDrive cloud-only vào `Allocated`.
  - **Multi-Tab & Combined Scan:** mở nhiều tab quét độc lập hoặc gộp nhiều ổ đĩa/thư mục vào một tab `[Combined]`, kèm danh sách loại trừ (`exclude_patterns`).
- **Giao diện Windows 11 Fluent × TreeSize Pro (VI / EN, Dark / Light):**
  - **Cây thư mục ảo hóa (Left Tree):** hiển thị thanh tỷ lệ `%` trực quan, tùy chỉnh cột (`Size`, `Allocated`, `% of Parent`, `Files`, `Folders`, `Modified`, `Created`, `Accessed`, `Attributes`, `Compression %`) và cột `+Δ / -Δ` khi so sánh Snapshot.
  - **10 tab phân tích (Right Workspace):** `Details`, `File View` (xem phẳng toàn bộ tệp kiểu WizTree), `Charts` (`Treemap` Canvas 60fps + `Pie` + `Bar`), `Extensions`, `Age of Files`, `Users` (chủ sở hữu tệp Windows), `Search` (với các preset sẵn), `Duplicates` (băm BLAKE3 3 bước + Hardlink Deduplicate), `Dev Sweeper`, và `Windows Bloat`.
  - **Live Tree Filter:** lọc toàn bộ cây và các tab phân tích theo thời gian thực (`*.mp4; -*.tmp`, regex, kích thước, loại tệp).
- **Dev Sweeper & Windows Bloat Inspector:**
  - **Dev Sweeper:** tự nhận diện `node_modules`, `target/`, `.wrangler`, `.turbo`, `.next`, `.nuxt`, `.svelte-kit`, `.venv`, `__pycache__`, `.gradle`, `bin`/`obj`, `dist`/`build` kèm kiểm tra project marker và tuổi source code, cộng thêm mục Global Dev Caches.
  - **Windows Bloat Inspector:** thống kê chỉ đọc `hiberfil.sys`, `pagefile.sys`, `swapfile.sys`, `$Recycle.Bin`, `%TEMP%`, `Windows\Temp`, `SoftwareDistribution\Download`, `WinSxS`, và WSL2/Docker `.vhdx` kèm lệnh/công cụ dọn an toàn.
- **Thao tác tệp hàng loạt & Export / Snapshot:**
  - Xóa vào Recycle Bin (`Del`), xóa vĩnh viễn có xác nhận (`Shift+Del`), Move / Copy / Archive `.zip` (giữ cấu trúc thư mục hoặc làm phẳng).
  - Export **CSV (UTF-8 BOM)**, **WizTree CSV**, **JSON**, **HTML Report**, **Clipboard TSV**, và Import WizTree/cuadisk CSV thành tab chỉ đọc.
  - Lưu & so sánh Snapshot `.cdsnap` (nén zstd).
- **Tích hợp Windows & Portable Mode:**
  - **Portable Mode:** mặc định lưu `settings.json` tại `%APPDATA%\cuadisk\settings.json`; nếu có tệp `cuadisk.portable` cạnh `cuadisk.exe`, cấu hình sẽ lưu ngay tại thư mục chứa `cuadisk.exe`.
  - **Windows Explorer Context Menu:** bật/tắt `"Scan with cuadisk"` sạch sẽ trong `HKCU\Software\Classes` (không cần quyền Admin).

## Sử dụng qua CLI

- **Mở giao diện và quét ngay:**
  ```powershell
  .\cuadisk.exe D:\Projects
  .\cuadisk.exe C:\ D:\
  ```
- **Chế độ Headless (không mở cửa sổ UI):**
  ```powershell
  .\cuadisk.exe --scan D:\Projects --export-json report.json --exclude node_modules --exclude "*.tmp"
  .\cuadisk.exe --scan D:\ --export-csv out.csv --export-wiztree-csv wt.csv --export-html report.html --save-snapshot baseline.cdsnap
  ```

## Phím tắt

- `Ctrl+F`: focus ô Live Tree Filter
- `F5`: quét lại tab hiện tại
- `Ctrl+,`: mở Cài đặt (`Settings`)
- `Del` / `Shift+Del` / `Ctrl+A`: thao tác trên lưới tệp/thư mục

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
