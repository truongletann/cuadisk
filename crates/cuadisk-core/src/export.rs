use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::scanner::to_extended_path;
use crate::store::{NodeFlags, NodeId, ScanMode, ScanStore};
use crate::{CoreError, CoreResult};

const UTF8_BOM: &str = "\u{FEFF}";
const MAX_HTML_TOP_FOLDERS: usize = 12;
const MAX_HTML_TOP_FILES: usize = 50;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportFormat {
    CsvExcelBom,
    WizTreeCsv,
    Json,
    HtmlReport,
    ClipboardTsv,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonExportDocument {
    pub root_path: String,
    pub scope_path: String,
    pub exported_at_secs: i64,
    pub total_logical: u64,
    pub total_allocated: u64,
    pub total_files: u64,
    pub total_folders: u64,
    pub items: Vec<JsonExportItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonExportItem {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub extension: String,
    pub logical_size: u64,
    pub allocated_size: u64,
    pub percent_of_scope: f64,
    pub file_count: u32,
    pub folder_count: u32,
    pub modified_secs: i64,
    pub attributes: String,
}

#[derive(Debug, Clone)]
struct ExportRow {
    id: NodeId,
    path: String,
    name: String,
    extension: String,
    is_dir: bool,
    logical_size: u64,
    allocated_size: u64,
    percent_of_scope: f64,
    file_count: u32,
    folder_count: u32,
    mtime_secs: i64,
    flags: NodeFlags,
}

pub fn export_scan(
    store: &ScanStore,
    scope: NodeId,
    format: ExportFormat,
    dest: Option<&Path>,
) -> CoreResult<String> {
    if scope.is_none() || scope.index() >= store.len() || store.node(scope).is_tombstoned() {
        return Err(CoreError::NotFound(format!(
            "scope node {} not found",
            scope.0
        )));
    }

    let content = match format {
        ExportFormat::CsvExcelBom => render_csv_excel_bom(store, scope),
        ExportFormat::WizTreeCsv => render_wiztree_csv(store, scope),
        ExportFormat::Json => render_json(store, scope)?,
        ExportFormat::HtmlReport => render_html_report(store, scope),
        ExportFormat::ClipboardTsv => render_clipboard_tsv(store, scope),
    };

    if let Some(path) = dest {
        write_atomic(path, content.as_bytes())?;
        if format != ExportFormat::ClipboardTsv {
            return Ok(path.to_string_lossy().into_owned());
        }
    }

    Ok(content)
}

fn current_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) fn write_atomic(dest: &Path, data: &[u8]) -> CoreResult<()> {
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(to_extended_path(parent))?;
        }
    }

    let seq = TMP_COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
    let base_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("export");
    let tmp_path = dest.with_file_name(format!("{base_name}.{}.{seq}.tmp", std::process::id()));
    let ext_tmp = to_extended_path(&tmp_path);
    let ext_dest = to_extended_path(dest);

    let write_res = (|| -> CoreResult<()> {
        let file = File::create(&ext_tmp)?;
        let mut writer = BufWriter::new(file);
        writer.write_all(data)?;
        writer.flush()?;
        let file = writer
            .into_inner()
            .map_err(|e| CoreError::Io(e.into_error()))?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&ext_tmp);
        return Err(err);
    }

    if let Err(err) = std::fs::rename(&ext_tmp, &ext_dest) {
        let _ = std::fs::remove_file(&ext_tmp);
        return Err(CoreError::Io(err));
    }

    Ok(())
}

fn format_attributes(flags: NodeFlags, include_dir: bool) -> String {
    let mut out = String::with_capacity(6);
    if flags.contains(NodeFlags::READONLY) {
        out.push('R');
    }
    if flags.contains(NodeFlags::HIDDEN) {
        out.push('H');
    }
    if flags.contains(NodeFlags::SYSTEM) {
        out.push('S');
    }
    if include_dir && flags.contains(NodeFlags::DIR) {
        out.push('D');
    }
    if flags.contains(NodeFlags::ARCHIVE) {
        out.push('A');
    }
    if flags.contains(NodeFlags::COMPRESSED) {
        out.push('C');
    }
    out
}

fn format_utc_timestamp(secs: i64) -> String {
    if secs <= 0 {
        return String::new();
    }
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + i64::from(m <= 2);

    format!("{year:04}-{m:02}-{d:02} {hour:02}:{minute:02}:{second:02}")
}

fn days_from_civil(year: i64, month: u32, day: u32) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m_i = i64::from(month);
    let doy = (153 * (m_i + if m_i > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

fn parse_timestamp(raw: &str) -> i64 {
    let s = raw.trim();
    if s.is_empty() {
        return 0;
    }
    if let Ok(epoch) = s.parse::<i64>() {
        return epoch;
    }
    let s = s.strip_suffix('Z').unwrap_or(s);
    let (date_part, time_part) = match s.find([' ', 'T']) {
        Some(idx) => (&s[..idx], Some(&s[idx + 1..])),
        None => (s, None),
    };
    let date_segs: Vec<&str> = date_part.split(['-', '/']).collect();
    if date_segs.len() != 3 {
        return 0;
    }
    let Ok(year) = date_segs[0].parse::<i64>() else {
        return 0;
    };
    let Ok(month) = date_segs[1].parse::<u32>() else {
        return 0;
    };
    let Ok(day) = date_segs[2].parse::<u32>() else {
        return 0;
    };
    let Some(days) = days_from_civil(year, month, day) else {
        return 0;
    };

    let (hour, minute, second) = if let Some(tp) = time_part {
        let time_core = tp.split('.').next().unwrap_or(tp);
        let t_segs: Vec<&str> = time_core.split(':').collect();
        let h = t_segs.first().and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        let m = t_segs.get(1).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        let sec = t_segs.get(2).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        if !(0..=23).contains(&h) || !(0..=59).contains(&m) || !(0..=59).contains(&sec) {
            return 0;
        }
        (h, m, sec)
    } else {
        (0, 0, 0)
    };

    days * 86_400 + hour * 3_600 + minute * 60 + second
}

#[inline]
fn percent_of_scope(part: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        ((part as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
    }
}

fn cmp_ignore_case(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().flat_map(char::to_lowercase);
    let mut bi = b.chars().flat_map(char::to_lowercase);
    loop {
        match (ai.next(), bi.next()) {
            (Some(ca), Some(cb)) => {
                let ord = ca.cmp(&cb);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
        }
    }
}

fn count_visible_folders(store: &ScanStore, id: NodeId, cache: &mut HashMap<NodeId, u32>) -> u32 {
    if !store.node(id).is_dir() {
        return 0;
    }
    if store.active_filter().is_none() {
        return store.node(id).folder_count;
    }
    let mut total = 0u32;
    for child in store.children_of(id) {
        if store.is_node_visible(child) && store.node(child).is_dir() {
            let sub = count_visible_folders(store, child, cache);
            total = total.saturating_add(1).saturating_add(sub);
        }
    }
    cache.insert(id, total);
    total
}

fn collect_export_rows(store: &ScanStore, scope: NodeId, include_scope: bool) -> Vec<ExportRow> {
    if !store.is_node_visible(scope) {
        return Vec::new();
    }
    let (scope_logical, _, _) = store.effective_sizes(scope);
    let mut folder_count_cache = HashMap::new();
    if store.active_filter().is_some() {
        let _ = count_visible_folders(store, scope, &mut folder_count_cache);
    }

    let make_row = |id: NodeId| -> ExportRow {
        let node = store.node(id);
        let (logical_size, allocated_size, file_count) = store.effective_sizes(id);
        let folder_count = if !node.is_dir() {
            0
        } else if store.active_filter().is_none() {
            node.folder_count
        } else {
            folder_count_cache.get(&id).copied().unwrap_or(0)
        };
        ExportRow {
            id,
            path: store.node_path(id),
            name: store.name(id).to_owned(),
            extension: store.extension(id).to_owned(),
            is_dir: node.is_dir(),
            logical_size,
            allocated_size,
            percent_of_scope: percent_of_scope(logical_size, scope_logical),
            file_count,
            folder_count,
            mtime_secs: node.mtime_secs,
            flags: node.flags,
        }
    };

    let mut rows = Vec::new();
    if include_scope {
        rows.push(make_row(scope));
    }

    let mut stack = Vec::new();
    let push_sorted_children = |parent: NodeId, stack: &mut Vec<NodeId>| {
        let mut children: Vec<(NodeId, u64)> = store
            .children_of(parent)
            .filter(|&c| store.is_node_visible(c))
            .map(|c| (c, store.effective_sizes(c).0))
            .collect();
        children.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| cmp_ignore_case(store.name(a.0), store.name(b.0)))
                .then_with(|| a.0 .0.cmp(&b.0 .0))
        });
        for (cid, _) in children.into_iter().rev() {
            stack.push(cid);
        }
    };

    push_sorted_children(scope, &mut stack);
    while let Some(id) = stack.pop() {
        rows.push(make_row(id));
        if store.node(id).is_dir() {
            push_sorted_children(id, &mut stack);
        }
    }

    rows
}

fn push_csv_field(out: &mut String, field: &str) {
    if field.contains([',', '"', '\r', '\n']) {
        out.push('"');
        for ch in field.chars() {
            if ch == '"' {
                out.push_str("\"\"");
            } else {
                out.push(ch);
            }
        }
        out.push('"');
    } else {
        out.push_str(field);
    }
}

fn sanitize_tsv_field(field: &str) -> String {
    if !field.contains(['\t', '\r', '\n']) {
        return field.to_owned();
    }
    field
        .chars()
        .map(|c| match c {
            '\t' | '\r' | '\n' => ' ',
            _ => c,
        })
        .collect()
}

fn render_csv_excel_bom(store: &ScanStore, scope: NodeId) -> String {
    let rows = collect_export_rows(store, scope, true);
    let mut out = String::with_capacity(256 + rows.len() * 96);
    out.push_str(UTF8_BOM);
    out.push_str("Path,Name,Type,Size,Allocated,Percent,Files,Folders,Modified,Attributes\r\n");

    for row in &rows {
        push_csv_field(&mut out, &row.path);
        out.push(',');
        push_csv_field(&mut out, &row.name);
        out.push(',');
        out.push_str(if row.is_dir { "Folder" } else { "File" });
        let _ = write!(
            out,
            ",{},{},{:.2},{},{},",
            row.logical_size,
            row.allocated_size,
            row.percent_of_scope,
            row.file_count,
            row.folder_count
        );
        push_csv_field(&mut out, &format_utc_timestamp(row.mtime_secs));
        out.push(',');
        push_csv_field(&mut out, &format_attributes(row.flags, false));
        out.push_str("\r\n");
    }

    out
}

fn render_wiztree_csv(store: &ScanStore, scope: NodeId) -> String {
    let rows = collect_export_rows(store, scope, true);
    let mut out = String::with_capacity(256 + rows.len() * 88);
    out.push_str(UTF8_BOM);
    out.push_str("File Name,Size,Allocated,Modified,Attributes,Files,Folders\r\n");

    let posix_mode = matches!(
        store.scan_mode(),
        ScanMode::Apfs | ScanMode::Posix | ScanMode::Ssh
    );
    for row in &rows {
        let wiz_path = if row.is_dir && !row.path.ends_with('\\') && !row.path.ends_with('/') {
            let sep = if row.path.starts_with('/') || posix_mode {
                '/'
            } else {
                '\\'
            };
            format!("{}{sep}", row.path)
        } else {
            row.path.clone()
        };
        push_csv_field(&mut out, &wiz_path);
        let _ = write!(out, ",{},{}", row.logical_size, row.allocated_size);
        out.push(',');
        push_csv_field(&mut out, &format_utc_timestamp(row.mtime_secs));
        out.push(',');
        push_csv_field(&mut out, &format_attributes(row.flags, true));
        let files_col = if row.is_dir { row.file_count } else { 0 };
        let _ = write!(out, ",{},{}", files_col, row.folder_count);
        out.push_str("\r\n");
    }

    out
}

fn render_clipboard_tsv(store: &ScanStore, scope: NodeId) -> String {
    let rows = collect_export_rows(store, scope, true);
    let mut out = String::with_capacity(256 + rows.len() * 96);
    out.push_str("Path\tName\tType\tSize\tAllocated\tPercent\tFiles\tFolders\tModified\tAttributes\n");

    for row in &rows {
        let _ = writeln!(
            out,
            "{}\t{}\t{}\t{}\t{}\t{:.2}\t{}\t{}\t{}\t{}",
            sanitize_tsv_field(&row.path),
            sanitize_tsv_field(&row.name),
            if row.is_dir { "Folder" } else { "File" },
            row.logical_size,
            row.allocated_size,
            row.percent_of_scope,
            row.file_count,
            row.folder_count,
            format_utc_timestamp(row.mtime_secs),
            format_attributes(row.flags, false),
        );
    }

    out
}

fn render_json(store: &ScanStore, scope: NodeId) -> CoreResult<String> {
    let (total_logical, total_allocated, total_files) = if store.is_node_visible(scope) {
        store.effective_sizes(scope)
    } else {
        (0, 0, 0)
    };
    let include_scope = !store.node(scope).is_dir();
    let rows = collect_export_rows(store, scope, include_scope);
    let total_folders = if !store.is_node_visible(scope) || !store.node(scope).is_dir() {
        0
    } else if store.active_filter().is_none() {
        store.node(scope).folder_count as u64
    } else {
        let mut cache = HashMap::new();
        count_visible_folders(store, scope, &mut cache) as u64
    };

    let items = rows
        .into_iter()
        .map(|row| JsonExportItem {
            path: row.path,
            name: row.name,
            is_dir: row.is_dir,
            extension: row.extension,
            logical_size: row.logical_size,
            allocated_size: row.allocated_size,
            percent_of_scope: (row.percent_of_scope * 100.0).round() / 100.0,
            file_count: row.file_count,
            folder_count: row.folder_count,
            modified_secs: row.mtime_secs,
            attributes: format_attributes(row.flags, false),
        })
        .collect();

    let doc = JsonExportDocument {
        root_path: store.root_path().to_owned(),
        scope_path: store.node_path(scope),
        exported_at_secs: current_epoch_secs(),
        total_logical,
        total_allocated,
        total_files: total_files as u64,
        total_folders,
        items,
    };

    serde_json::to_string_pretty(&doc)
        .map_err(|e| CoreError::Other(format!("failed to serialize JSON export: {e}")))
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn format_human_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn render_html_report(store: &ScanStore, scope: NodeId) -> String {
    let scope_path = store.node_path(scope);
    let root_path = store.root_path();
    let exported_at = format_utc_timestamp(current_epoch_secs());
    let visible = store.is_node_visible(scope);
    let (total_logical, total_allocated, total_files) = if visible {
        store.effective_sizes(scope)
    } else {
        (0, 0, 0)
    };
    let total_folders = if !visible || !store.node(scope).is_dir() {
        0
    } else if store.active_filter().is_none() {
        store.node(scope).folder_count
    } else {
        let mut cache = HashMap::new();
        count_visible_folders(store, scope, &mut cache)
    };

    let rows = collect_export_rows(store, scope, false);

    // Top folders (direct visible children under scope, preferring folders)
    let mut direct_children: Vec<(String, u64, bool)> = if visible {
        store
            .children_of(scope)
            .filter(|&c| store.is_node_visible(c))
            .map(|c| {
                let (logical, _, _) = store.effective_sizes(c);
                (store.name(c).to_owned(), logical, store.node(c).is_dir())
            })
            .filter(|(_, size, _)| *size > 0)
            .collect()
    } else {
        Vec::new()
    };
    direct_children.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| cmp_ignore_case(&a.0, &b.0)));
    direct_children.truncate(MAX_HTML_TOP_FOLDERS);

    // Top 50 largest visible files under scope (or scope itself if scope is a file)
    let mut top_files: Vec<ExportRow> = if !store.node(scope).is_dir() && visible {
        collect_export_rows(store, scope, true)
    } else {
        rows.into_iter().filter(|r| !r.is_dir).collect()
    };
    top_files.sort_by(|a, b| {
        b.logical_size
            .cmp(&a.logical_size)
            .then_with(|| cmp_ignore_case(&a.path, &b.path))
            .then_with(|| a.id.0.cmp(&b.id.0))
    });
    top_files.truncate(MAX_HTML_TOP_FILES);

    let esc_scope = html_escape(&scope_path);
    let esc_root = html_escape(root_path);
    let esc_exported = html_escape(&exported_at);

    let mut svg = String::new();
    if direct_children.is_empty() {
        svg.push_str("<p class=\"muted\">Không có thư mục con để hiển thị biểu đồ.</p>");
    } else {
        let max_bytes = direct_children[0].1.max(1);
        let row_h = 34usize;
        let top_pad = 12usize;
        let svg_h = top_pad + direct_children.len() * row_h + 12;
        let label_x = 8;
        let bar_x = 240;
        let max_bar_w = 400.0_f64;
        let _ = writeln!(
            svg,
            "<svg viewBox=\"0 0 820 {svg_h}\" width=\"100%\" height=\"{svg_h}\" role=\"img\" aria-label=\"Top folders bar chart\">"
        );
        for (idx, (name, bytes, is_dir)) in direct_children.iter().enumerate() {
            let y = top_pad + idx * row_h;
            let bar_w = ((*bytes as f64 / max_bytes as f64) * max_bar_w).max(2.0);
            let pct = percent_of_scope(*bytes, total_logical);
            let display_name = if *is_dir {
                format!("{name}/")
            } else {
                name.clone()
            };
            let truncated = if display_name.chars().count() > 28 {
                let prefix: String = display_name.chars().take(27).collect();
                format!("{prefix}…")
            } else {
                display_name
            };
            let fill = if *is_dir { "#38bdf8" } else { "#a78bfa" };
            let _ = writeln!(
                svg,
                "  <g>\
                <title>{title}</title>\
                <text x=\"{label_x}\" y=\"{ty}\" fill=\"#cbd5e1\" font-size=\"12\">{label}</text>\
                <rect x=\"{bar_x}\" y=\"{ry}\" width=\"{bar_w:.1}\" height=\"18\" rx=\"4\" fill=\"{fill}\" />\
                <text x=\"652\" y=\"{ty}\" fill=\"#e2e8f0\" font-size=\"12\">{size_text} ({pct:.1}%)</text>\
                </g>",
                title = html_escape(&format!("{name} — {}", format_human_bytes(*bytes))),
                ty = y + 15,
                ry = y + 2,
                label = html_escape(&truncated),
                size_text = html_escape(&format_human_bytes(*bytes)),
            );
        }
        svg.push_str("</svg>");
    }

    let mut table_rows = String::new();
    if top_files.is_empty() {
        table_rows.push_str(
            "<tr><td colspan=\"7\" class=\"muted\">Không có tệp nào trong phạm vi này.</td></tr>",
        );
    } else {
        for (idx, file) in top_files.iter().enumerate() {
            let ext = if file.extension.is_empty() {
                "—".to_owned()
            } else {
                format!(".{}", file.extension)
            };
            let _ = writeln!(
                table_rows,
                "<tr>\
                <td class=\"num\">{}</td>\
                <td>{}</td>\
                <td class=\"path\">{}</td>\
                <td>{}</td>\
                <td class=\"num\">{}</td>\
                <td class=\"num\">{}</td>\
                <td class=\"num\">{:.2}%</td>\
                <td class=\"num\">{}</td>\
                </tr>",
                idx + 1,
                html_escape(&file.name),
                html_escape(&file.path),
                html_escape(&ext),
                html_escape(&format_human_bytes(file.logical_size)),
                html_escape(&format_human_bytes(file.allocated_size)),
                file.percent_of_scope,
                html_escape(&format_utc_timestamp(file.mtime_secs)),
            );
        }
    }

    format!(
        r#"<!DOCTYPE html>
<html lang="vi">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>cuadisk Report - {esc_scope}</title>
  <style>
    :root {{ color-scheme: dark; --bg: #0f172a; --card: #1e293b; --border: #334155; --text: #f1f5f9; --muted: #94a3b8; --accent: #38bdf8; }}
    * {{ box-sizing: border-box; }}
    body {{ margin: 0; padding: 24px; font-family: "Segoe UI", system-ui, -apple-system, sans-serif; background: var(--bg); color: var(--text); line-height: 1.5; }}
    .wrap {{ max-width: 1120px; margin: 0 auto; }}
    header {{ margin-bottom: 20px; border-bottom: 1px solid var(--border); padding-bottom: 14px; }}
    h1 {{ margin: 0 0 6px; font-size: 20px; color: var(--accent); }}
    h2 {{ margin: 0 0 12px; font-size: 15px; color: var(--text); }}
    .meta {{ color: var(--muted); font-size: 12.5px; word-break: break-all; }}
    .cards {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 12px; margin-bottom: 20px; }}
    .card {{ background: var(--card); border: 1px solid var(--border); border-radius: 8px; padding: 12px 14px; }}
    .card-label {{ font-size: 11.5px; color: var(--muted); text-transform: uppercase; letter-spacing: 0.04em; }}
    .card-value {{ font-size: 18px; font-weight: 600; margin-top: 4px; }}
    .panel {{ background: var(--card); border: 1px solid var(--border); border-radius: 8px; padding: 16px; margin-bottom: 20px; overflow-x: auto; }}
    table {{ width: 100%; border-collapse: collapse; font-size: 12.5px; }}
    th, td {{ padding: 7px 10px; border-bottom: 1px solid var(--border); text-align: left; }}
    th {{ color: var(--muted); font-weight: 600; white-space: nowrap; }}
    td.num, th.num {{ text-align: right; font-variant-numeric: tabular-nums; white-space: nowrap; }}
    td.path {{ word-break: break-all; color: var(--muted); max-width: 420px; }}
    .muted {{ color: var(--muted); font-size: 13px; }}
    @media print {{ body {{ background: #fff; color: #111; }} .card, .panel {{ background: #fff; border-color: #ddd; }} }}
  </style>
</head>
<body>
  <div class="wrap">
    <header>
      <h1>cuadisk Disk Usage Report</h1>
      <div class="meta">Scope: <strong>{esc_scope}</strong> · Root: {esc_root} · Generated: {esc_exported} UTC</div>
    </header>
    <section class="cards">
      <div class="card"><div class="card-label">Logical Size</div><div class="card-value">{logical_human}</div></div>
      <div class="card"><div class="card-label">Allocated Size</div><div class="card-value">{alloc_human}</div></div>
      <div class="card"><div class="card-label">Files</div><div class="card-value">{total_files}</div></div>
      <div class="card"><div class="card-label">Folders</div><div class="card-value">{total_folders}</div></div>
    </section>
    <section class="panel">
      <h2>Top Folders</h2>
      {svg}
    </section>
    <section class="panel">
      <h2>Top 50 Largest Files</h2>
      <table>
        <thead>
          <tr><th class="num">#</th><th>Name</th><th>Path</th><th>Ext</th><th class="num">Size</th><th class="num">Allocated</th><th class="num">%</th><th class="num">Modified (UTC)</th></tr>
        </thead>
        <tbody>
          {table_rows}
        </tbody>
      </table>
    </section>
  </div>
</body>
</html>
"#,
        logical_human = html_escape(&format_human_bytes(total_logical)),
        alloc_human = html_escape(&format_human_bytes(total_allocated)),
    )
}

fn parse_csv_records(input: &str) -> CoreResult<Vec<Vec<String>>> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum State {
        FieldStart,
        Unquoted,
        Quoted,
        AfterQuote,
    }

    let input = input.strip_prefix(UTF8_BOM).unwrap_or(input);
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut state = State::FieldStart;

    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match state {
            State::FieldStart => match ch {
                '"' => state = State::Quoted,
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    if !row.is_empty() || !field.is_empty() {
                        row.push(std::mem::take(&mut field));
                        records.push(std::mem::take(&mut row));
                    }
                }
                '\n' => {
                    if !row.is_empty() || !field.is_empty() {
                        row.push(std::mem::take(&mut field));
                        records.push(std::mem::take(&mut row));
                    }
                }
                _ => {
                    field.push(ch);
                    state = State::Unquoted;
                }
            },
            State::Unquoted => match ch {
                ',' => {
                    row.push(std::mem::take(&mut field));
                    state = State::FieldStart;
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut row));
                    state = State::FieldStart;
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut row));
                    state = State::FieldStart;
                }
                '"' => {
                    return Err(CoreError::InvalidInput(
                        "unexpected quote inside unquoted CSV field".into(),
                    ));
                }
                _ => field.push(ch),
            },
            State::Quoted => match ch {
                '"' => {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        state = State::AfterQuote;
                    }
                }
                _ => field.push(ch),
            },
            State::AfterQuote => match ch {
                ',' => {
                    row.push(std::mem::take(&mut field));
                    state = State::FieldStart;
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut row));
                    state = State::FieldStart;
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut row));
                    state = State::FieldStart;
                }
                ' ' | '\t' => {}
                _ => {
                    return Err(CoreError::InvalidInput(
                        "unexpected character after closing CSV quote".into(),
                    ));
                }
            },
        }
    }

    if state == State::Quoted {
        return Err(CoreError::InvalidInput(
            "unterminated quoted field in CSV".into(),
        ));
    }

    if !row.is_empty() || !field.is_empty() {
        row.push(field);
        records.push(row);
    }

    Ok(records)
}

#[derive(Debug, Clone)]
struct CsvColumnMap {
    path_idx: usize,
    type_idx: Option<usize>,
    size_idx: usize,
    allocated_idx: Option<usize>,
    modified_idx: Option<usize>,
    attributes_idx: Option<usize>,
}

fn build_column_map(header: &[String]) -> CoreResult<CsvColumnMap> {
    let mut path_idx = None;
    let mut type_idx = None;
    let mut size_idx = None;
    let mut allocated_idx = None;
    let mut modified_idx = None;
    let mut attributes_idx = None;

    for (idx, raw) in header.iter().enumerate() {
        let key = raw.trim().strip_prefix(UTF8_BOM).unwrap_or(raw.trim()).to_ascii_lowercase();
        match key.as_str() {
            "file name" | "filename" | "path" | "full path" => {
                if path_idx.is_none() {
                    path_idx = Some(idx);
                }
            }
            "type" => type_idx = Some(idx),
            "size" | "logical size" => size_idx = Some(idx),
            "allocated" | "allocated size" | "size on disk" => allocated_idx = Some(idx),
            "modified" | "last modified" => modified_idx = Some(idx),
            "attributes" => attributes_idx = Some(idx),
            _ => {}
        }
    }

    let path_idx = path_idx.ok_or_else(|| {
        CoreError::InvalidInput("CSV header missing 'File Name' or 'Path' column".into())
    })?;
    let size_idx = size_idx
        .ok_or_else(|| CoreError::InvalidInput("CSV header missing 'Size' column".into()))?;

    Ok(CsvColumnMap {
        path_idx,
        type_idx,
        size_idx,
        allocated_idx,
        modified_idx,
        attributes_idx,
    })
}

fn parse_attributes(raw: &str, is_dir: bool) -> NodeFlags {
    let mut flags = if is_dir {
        NodeFlags::DIR
    } else {
        NodeFlags::empty()
    };
    for ch in raw.chars() {
        match ch.to_ascii_uppercase() {
            'R' => flags.insert(NodeFlags::READONLY),
            'H' => flags.insert(NodeFlags::HIDDEN),
            'S' => flags.insert(NodeFlags::SYSTEM),
            'A' => flags.insert(NodeFlags::ARCHIVE),
            'C' => flags.insert(NodeFlags::COMPRESSED),
            'D' => flags.insert(NodeFlags::DIR),
            _ => {}
        }
    }
    flags
}

fn split_windows_path(raw: &str) -> (String, Vec<String>) {
    let trimmed = raw.trim();
    if trimmed.starts_with('/') {
        let segs = trimmed
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        return ("/".to_owned(), segs);
    }

    let replaced = trimmed.replace('/', "\\");
    let trimmed_end = replaced.trim_end_matches('\\');

    if let Some(unc_rest) = trimmed_end.strip_prefix("\\\\") {
        let mut parts = unc_rest.split('\\').filter(|s| !s.is_empty());
        if let (Some(server), Some(share)) = (parts.next(), parts.next()) {
            let anchor = format!("\\\\{server}\\{share}");
            let segs = parts.map(str::to_owned).collect();
            return (anchor, segs);
        }
    }

    let bytes = replaced.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let anchor = format!("{}:\\", (bytes[0] as char).to_ascii_uppercase());
        let rest = replaced[2..].trim_start_matches('\\').trim_end_matches('\\');
        let segs = if rest.is_empty() {
            Vec::new()
        } else {
            rest.split('\\')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        };
        return (anchor, segs);
    }

    let segs = trimmed_end
        .trim_start_matches('\\')
        .split('\\')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    (String::new(), segs)
}

fn join_anchor_and_segments(anchor: &str, segs: &[String]) -> String {
    if anchor == "/" {
        if segs.is_empty() {
            return "/".to_owned();
        }
        return format!("/{}", segs.join("/"));
    }
    if anchor.is_empty() {
        return segs.join("\\");
    }
    if segs.is_empty() {
        return anchor.to_owned();
    }
    let base = anchor.trim_end_matches('\\');
    format!("{base}\\{}", segs.join("\\"))
}

struct ParsedCsvEntry {
    anchor: String,
    segments: Vec<String>,
    is_dir: bool,
    logical_size: u64,
    allocated_size: u64,
    mtime_secs: i64,
    flags: NodeFlags,
}

struct ImportNode {
    name: String,
    is_dir: bool,
    logical_size: u64,
    allocated_size: u64,
    mtime_secs: i64,
    flags: NodeFlags,
    children: Vec<usize>,
    child_lookup: HashMap<String, usize>,
}

impl ImportNode {
    fn new(name: String, is_dir: bool) -> Self {
        Self {
            name,
            is_dir,
            logical_size: 0,
            allocated_size: 0,
            mtime_secs: 0,
            flags: if is_dir {
                NodeFlags::DIR
            } else {
                NodeFlags::empty()
            },
            children: Vec::new(),
            child_lookup: HashMap::new(),
        }
    }
}

pub fn import_wiztree_csv(path: &Path) -> CoreResult<ScanStore> {
    let raw_bytes = std::fs::read(to_extended_path(path))?;
    let text = String::from_utf8(raw_bytes)
        .map_err(|_| CoreError::InvalidInput("CSV file is not valid UTF-8".into()))?;

    let records = parse_csv_records(&text)?;
    if records.len() < 2 {
        return Err(CoreError::InvalidInput(
            "CSV file is empty or has no data rows".into(),
        ));
    }

    let cols = build_column_map(&records[0])?;
    let mut entries = Vec::with_capacity(records.len() - 1);

    for (row_idx, row) in records.iter().enumerate().skip(1) {
        if row.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        let raw_path = row
            .get(cols.path_idx)
            .map(String::as_str)
            .unwrap_or("")
            .trim_matches(['\r', '\n']);
        if raw_path.trim().is_empty() {
            return Err(CoreError::InvalidInput(format!(
                "CSV row {} has empty path",
                row_idx + 1
            )));
        }

        let size_raw = row
            .get(cols.size_idx)
            .map(|s| s.trim())
            .ok_or_else(|| {
                CoreError::InvalidInput(format!("CSV row {} missing Size column", row_idx + 1))
            })?;
        let logical_size = size_raw.parse::<u64>().map_err(|_| {
            CoreError::InvalidInput(format!(
                "CSV row {} has invalid Size '{size_raw}'",
                row_idx + 1
            ))
        })?;

        let allocated_size = match cols.allocated_idx.and_then(|i| row.get(i)) {
            Some(raw) if !raw.trim().is_empty() => raw.trim().parse::<u64>().map_err(|_| {
                CoreError::InvalidInput(format!(
                    "CSV row {} has invalid Allocated '{raw}'",
                    row_idx + 1
                ))
            })?,
            _ => logical_size,
        };

        let type_is_dir = cols
            .type_idx
            .and_then(|i| row.get(i))
            .is_some_and(|t| {
                let low = t.trim().to_ascii_lowercase();
                low == "folder" || low == "dir" || low == "directory"
            });
        let attr_raw = cols
            .attributes_idx
            .and_then(|i| row.get(i))
            .map(String::as_str)
            .unwrap_or("");
        let attr_is_dir = attr_raw.chars().any(|c| c.eq_ignore_ascii_case(&'D'));
        let path_is_dir = raw_path.ends_with('\\') || raw_path.ends_with('/');
        let is_dir = type_is_dir || attr_is_dir || path_is_dir;

        let mtime_secs = cols
            .modified_idx
            .and_then(|i| row.get(i))
            .map(|s| parse_timestamp(s))
            .unwrap_or(0);
        let flags = parse_attributes(attr_raw, is_dir);
        let (anchor, segments) = split_windows_path(raw_path);

        entries.push(ParsedCsvEntry {
            anchor,
            segments,
            is_dir,
            logical_size,
            allocated_size,
            mtime_secs,
            flags,
        });
    }

    if entries.is_empty() {
        return Err(CoreError::InvalidInput(
            "CSV file contains no valid data rows".into(),
        ));
    }

    let first_anchor = entries[0].anchor.clone();
    let same_anchor = entries
        .iter()
        .all(|e| e.anchor.eq_ignore_ascii_case(&first_anchor));

    let (root_path, common_prefix_len) = if same_anchor {
        let mut prefix_len = if entries[0].is_dir {
            entries[0].segments.len()
        } else {
            entries[0].segments.len().saturating_sub(1)
        };
        for entry in entries.iter().skip(1) {
            let max_len = if entry.is_dir {
                entry.segments.len()
            } else {
                entry.segments.len().saturating_sub(1)
            };
            prefix_len = prefix_len.min(max_len);
            let mut matched = 0;
            while matched < prefix_len
                && entries[0].segments[matched].eq_ignore_ascii_case(&entry.segments[matched])
            {
                matched += 1;
            }
            prefix_len = matched;
        }
        let rp = join_anchor_and_segments(&first_anchor, &entries[0].segments[..prefix_len]);
        let rp = if rp.is_empty() {
            "Imported CSV".to_owned()
        } else {
            rp
        };
        (rp, prefix_len)
    } else {
        ("Imported CSV".to_owned(), 0)
    };

    let mut nodes = vec![ImportNode::new(root_path.clone(), true)];

    for entry in entries {
        let mut cur_idx = 0usize;
        let rel_segments: Vec<String> = if same_anchor {
            entry.segments[common_prefix_len..].to_vec()
        } else if entry.anchor.is_empty() {
            entry.segments
        } else {
            let mut all = vec![entry.anchor.trim_end_matches('\\').to_owned()];
            all.extend(entry.segments);
            all
        };

        if rel_segments.is_empty() {
            nodes[0].mtime_secs = entry.mtime_secs;
            nodes[0].flags = entry.flags | NodeFlags::DIR;
            continue;
        }

        let last_i = rel_segments.len() - 1;
        for (i, seg) in rel_segments.into_iter().enumerate() {
            let is_leaf = i == last_i;
            let key = seg.to_lowercase();
            let child_idx = if let Some(&existing) = nodes[cur_idx].child_lookup.get(&key) {
                if !is_leaf || entry.is_dir {
                    nodes[existing].is_dir = true;
                    nodes[existing].flags.insert(NodeFlags::DIR);
                }
                existing
            } else {
                let next_idx = nodes.len();
                let child_is_dir = !is_leaf || entry.is_dir;
                nodes.push(ImportNode::new(seg, child_is_dir));
                nodes[cur_idx].children.push(next_idx);
                nodes[cur_idx].child_lookup.insert(key, next_idx);
                next_idx
            };

            if is_leaf {
                nodes[child_idx].mtime_secs = entry.mtime_secs;
                if entry.is_dir || !nodes[child_idx].children.is_empty() {
                    nodes[child_idx].is_dir = true;
                    nodes[child_idx].flags = entry.flags | NodeFlags::DIR;
                    nodes[child_idx].logical_size = 0;
                    nodes[child_idx].allocated_size = 0;
                } else {
                    nodes[child_idx].flags = entry.flags;
                    nodes[child_idx].logical_size = entry.logical_size;
                    nodes[child_idx].allocated_size = entry.allocated_size;
                }
            }
            cur_idx = child_idx;
        }
    }

    let mut store = ScanStore::new(root_path, ScanMode::ImportedCsv);
    {
        let root = store.node_mut(store.root_id());
        root.mtime_secs = nodes[0].mtime_secs;
        root.flags = nodes[0].flags | NodeFlags::DIR;
    }

    let mut stack: Vec<(usize, NodeId)> = vec![(0, store.root_id())];
    while let Some((src_idx, dst_parent)) = stack.pop() {
        for &child_src in nodes[src_idx].children.iter().rev() {
            let child = &nodes[child_src];
            let is_dir = child.is_dir || !child.children.is_empty();
            let flags = if is_dir {
                child.flags | NodeFlags::DIR
            } else {
                child.flags
            };
            let (logical, allocated) = if is_dir {
                (0, 0)
            } else {
                (child.logical_size, child.allocated_size)
            };
            let dst_child = store.add_node(
                dst_parent,
                &child.name,
                flags,
                logical,
                allocated,
                child.mtime_secs,
                0,
                0,
                0,
            );
            if !child.children.is_empty() {
                stack.push((child_src, dst_child));
            }
        }
    }

    store.finalize_aggregation();
    Ok(store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::FilterSpec;
    use crate::store::{NodeFlags, ScanMode};

    fn build_unicode_sample_store() -> ScanStore {
        let mut store = ScanStore::new(r"D:\Tài liệu", ScanMode::Win32);
        let root = store.root_id();
        let docs = store.add_node(
            root,
            "Tài liệu",
            NodeFlags::DIR | NodeFlags::ARCHIVE,
            0,
            0,
            1_730_000_000,
            1_729_000_000,
            1_730_000_000,
            1,
        );
        store.add_node(
            docs,
            "Báo cáo.pdf",
            NodeFlags::ARCHIVE | NodeFlags::READONLY,
            12_345,
            16_384,
            1_730_000_123,
            1_729_000_000,
            1_730_000_123,
            2,
        );
        let media = store.add_node(
            root,
            "Media, Clips",
            NodeFlags::DIR,
            0,
            0,
            1_730_000_200,
            1_729_000_000,
            1_730_000_200,
            3,
        );
        store.add_node(
            media,
            r#"video "final", cut.mp4"#,
            NodeFlags::HIDDEN,
            50_000,
            53_248,
            1_730_000_500,
            1_729_000_000,
            1_730_000_500,
            4,
        );
        store.finalize_aggregation();
        store
    }

    #[test]
    fn exports_utf8_bom_wiztree_csv_with_vietnamese_and_reimports_into_store() {
        let tmp = tempfile::tempdir().unwrap();
        let csv_path = tmp.path().join("export.csv");
        let store = build_unicode_sample_store();
        export_scan(&store, store.root_id(), ExportFormat::WizTreeCsv, Some(&csv_path)).unwrap();
        let raw = std::fs::read(&csv_path).unwrap();
        assert_eq!(&raw[0..3], &[0xEF, 0xBB, 0xBF]);

        let text = std::str::from_utf8(&raw[3..]).unwrap();
        assert!(text.starts_with("File Name,Size,Allocated,Modified,Attributes,Files,Folders"));
        assert!(text.contains(r#"D:\Tài liệu\Tài liệu\"#));
        assert!(text.contains(r#"D:\Tài liệu\Tài liệu\Báo cáo.pdf"#));
        assert!(text.contains(r#""D:\Tài liệu\Media, Clips\video ""final"", cut.mp4""#));

        let imported = import_wiztree_csv(&csv_path).unwrap();
        assert_eq!(imported.scan_mode(), ScanMode::ImportedCsv);
        assert_eq!(
            imported.node(imported.root_id()).logical_size,
            store.node(store.root_id()).logical_size
        );
        assert_eq!(
            imported.node(imported.root_id()).allocated_size,
            store.node(store.root_id()).allocated_size
        );
        assert_eq!(
            imported.node(imported.root_id()).file_count,
            store.node(store.root_id()).file_count
        );

        let html_path = tmp.path().join("report.html");
        export_scan(&store, store.root_id(), ExportFormat::HtmlReport, Some(&html_path)).unwrap();
        let html = std::fs::read_to_string(&html_path).unwrap();
        assert!(html.contains("Báo cáo.pdf") && html.contains("<html"));
        assert!(html.contains("<svg"));
    }

    #[test]
    fn exports_csv_excel_bom_and_reimports_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let csv_path = tmp.path().join("excel.csv");
        let store = build_unicode_sample_store();
        export_scan(&store, store.root_id(), ExportFormat::CsvExcelBom, Some(&csv_path)).unwrap();
        let raw = std::fs::read(&csv_path).unwrap();
        assert_eq!(&raw[0..3], &[0xEF, 0xBB, 0xBF]);

        let text = std::str::from_utf8(&raw[3..]).unwrap();
        assert!(text.starts_with("Path,Name,Type,Size,Allocated,Percent,Files,Folders,Modified,Attributes"));
        assert!(text.contains(r#""video ""final"", cut.mp4""#));

        let imported = import_wiztree_csv(&csv_path).unwrap();
        assert_eq!(imported.scan_mode(), ScanMode::ImportedCsv);
        assert_eq!(
            imported.node(imported.root_id()).logical_size,
            store.node(store.root_id()).logical_size
        );
    }

    #[test]
    fn exports_json_clipboard_tsv_and_respects_filter_and_scope() {
        let mut store = build_unicode_sample_store();
        store
            .apply_filter(FilterSpec {
                include_globs: vec!["*.pdf".into()],
                ..Default::default()
            })
            .unwrap();

        let json_str =
            export_scan(&store, store.root_id(), ExportFormat::Json, None).unwrap();
        let doc: JsonExportDocument = serde_json::from_str(&json_str).unwrap();
        assert_eq!(doc.total_logical, 12_345);
        assert_eq!(doc.total_allocated, 16_384);
        assert_eq!(doc.total_files, 1);
        assert!(doc.items.iter().any(|i| i.name == "Báo cáo.pdf"));
        assert!(!doc.items.iter().any(|i| i.name.ends_with(".mp4")));

        let tsv = export_scan(&store, store.root_id(), ExportFormat::ClipboardTsv, None).unwrap();
        assert!(tsv.starts_with("Path\tName\tType\tSize\tAllocated\tPercent\tFiles\tFolders\tModified\tAttributes"));
        assert!(tsv.contains("Báo cáo.pdf"));
        assert!(!tsv.contains(".mp4"));
    }

    #[test]
    fn html_report_escapes_xss_characters_in_paths_and_names() {
        let mut store = ScanStore::new(r#"D:\<script>alert(1)</script>"#, ScanMode::Win32);
        let root = store.root_id();
        let folder = store.add_node(
            root,
            r#"bad"&<dir>"#,
            NodeFlags::DIR,
            0,
            0,
            1_730_000_000,
            0,
            0,
            1,
        );
        store.add_node(
            folder,
            r#"<img src=x onerror='alert(1)'>.txt"#,
            NodeFlags::empty(),
            4096,
            4096,
            1_730_000_000,
            0,
            0,
            2,
        );
        store.finalize_aggregation();

        let html = export_scan(&store, root, ExportFormat::HtmlReport, None).unwrap();
        assert!(!html.contains("<script>alert(1)</script>"));
        assert!(!html.contains("<img src=x onerror='alert(1)'>"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(html.contains("&lt;img src=x onerror=&#39;alert(1)&#39;&gt;.txt"));
    }

    #[test]
    fn import_wiztree_csv_rejects_empty_and_malformed_csv() {
        let tmp = tempfile::tempdir().unwrap();
        let empty_path = tmp.path().join("empty.csv");
        std::fs::write(&empty_path, "").unwrap();
        assert!(matches!(
            import_wiztree_csv(&empty_path),
            Err(CoreError::InvalidInput(_))
        ));

        let bad_header = tmp.path().join("bad_header.csv");
        std::fs::write(&bad_header, "Foo,Bar\n1,2\n").unwrap();
        assert!(matches!(
            import_wiztree_csv(&bad_header),
            Err(CoreError::InvalidInput(_))
        ));

        let bad_size = tmp.path().join("bad_size.csv");
        std::fs::write(
            &bad_size,
            "File Name,Size,Allocated,Modified,Attributes,Files,Folders\nD:\\a.txt,not_a_num,0,,,1,0\n",
        )
        .unwrap();
        assert!(matches!(
            import_wiztree_csv(&bad_size),
            Err(CoreError::InvalidInput(_))
        ));

        let unclosed_quote = tmp.path().join("unclosed.csv");
        std::fs::write(
            &unclosed_quote,
            "File Name,Size,Allocated,Modified,Attributes,Files,Folders\n\"D:\\unclosed.txt,10,10,,,1,0\n",
        )
        .unwrap();
        assert!(matches!(
            import_wiztree_csv(&unclosed_quote),
            Err(CoreError::InvalidInput(_))
        ));
    }

    #[test]
    fn posix_wiztree_csv_export_and_import_preserves_leading_slash_and_separators() {
        let tmp = tempfile::tempdir().unwrap();
        let csv_path = tmp.path().join("posix.csv");

        let mut store = ScanStore::new("/Users/alice", ScanMode::Apfs);
        let root = store.root_id();
        let docs = store.add_node(
            root,
            "Documents",
            NodeFlags::DIR,
            0,
            0,
            1_730_000_000,
            0,
            0,
            1,
        );
        store.add_node(
            docs,
            "doc.pdf",
            NodeFlags::empty(),
            12_345,
            16_384,
            1_730_000_123,
            0,
            0,
            2,
        );
        store.add_node(
            root,
            "notes.txt",
            NodeFlags::empty(),
            1_024,
            4_096,
            1_730_000_456,
            0,
            0,
            3,
        );
        store.finalize_aggregation();

        export_scan(&store, root, ExportFormat::WizTreeCsv, Some(&csv_path)).unwrap();
        let raw = std::fs::read(&csv_path).unwrap();
        let text = std::str::from_utf8(&raw[3..]).unwrap();
        assert!(text.contains("/Users/alice/Documents/"), "exported CSV:\n{text}");
        assert!(text.contains("/Users/alice/Documents/doc.pdf"), "exported CSV:\n{text}");
        assert!(text.contains("/Users/alice/notes.txt"), "exported CSV:\n{text}");
        assert!(!text.contains('\\'), "POSIX CSV must not contain backslashes:\n{text}");

        let imported = import_wiztree_csv(&csv_path).unwrap();
        assert_eq!(imported.scan_mode(), ScanMode::ImportedCsv);
        assert_eq!(imported.root_path(), "/Users/alice");
        assert_eq!(imported.node(imported.root_id()).logical_size, 13_369);
        assert_eq!(imported.node(imported.root_id()).allocated_size, 20_480);
        assert_eq!(imported.node(imported.root_id()).file_count, 2);

        let all_paths: Vec<String> = (0..imported.len())
            .map(|idx| imported.node_path(NodeId(idx as u32)))
            .collect();
        assert!(
            all_paths.iter().any(|p| p == "/Users/alice/Documents/doc.pdf"),
            "missing doc.pdf path in {all_paths:?}"
        );
        assert!(
            all_paths.iter().any(|p| p == "/Users/alice/notes.txt"),
            "missing notes.txt path in {all_paths:?}"
        );
        assert!(
            all_paths.iter().all(|p| !p.contains('\\') && !p.starts_with("//")),
            "unexpected path formatting in {all_paths:?}"
        );

        // Also verify root '/' round-trip (join_anchor_and_segments("/", []) == "/").
        let root_csv = tmp.path().join("posix_root.csv");
        let mut root_store = ScanStore::new("/", ScanMode::Posix);
        let r = root_store.root_id();
        let users = root_store.add_node(r, "Users", NodeFlags::DIR, 0, 0, 1_730_000_000, 0, 0, 1);
        let alice = root_store.add_node(users, "alice", NodeFlags::DIR, 0, 0, 1_730_000_000, 0, 0, 2);
        root_store.add_node(alice, "doc.pdf", NodeFlags::empty(), 4096, 4096, 1_730_000_000, 0, 0, 3);
        root_store.finalize_aggregation();

        export_scan(&root_store, r, ExportFormat::WizTreeCsv, Some(&root_csv)).unwrap();
        let reimported_root = import_wiztree_csv(&root_csv).unwrap();
        assert_eq!(reimported_root.root_path(), "/");
        let root_paths: Vec<String> = (0..reimported_root.len())
            .map(|idx| reimported_root.node_path(NodeId(idx as u32)))
            .collect();
        assert!(
            root_paths.iter().any(|p| p == "/Users/alice/doc.pdf"),
            "missing /Users/alice/doc.pdf in {root_paths:?}"
        );
        assert!(root_paths.iter().all(|p| !p.starts_with("//")));
    }
}
