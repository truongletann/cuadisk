use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Instant;

use clap::Parser;
use cuadisk_core::{
    export_scan, save_snapshot, scan_targets, CoreError, CoreResult, ExportFormat,
    ScanCancelToken, ScanOptions,
};

#[derive(Debug, Clone, PartialEq, Eq, Parser)]
#[command(
    name = "cuadisk",
    version,
    about = "Fast cross-platform disk analyzer & dev cleaner"
)]
pub struct CliArgs {
    /// Target drive(s) or folder(s) to scan on GUI launch
    #[arg(value_name = "TARGET_PATHS")]
    pub targets: Vec<String>,

    /// Run in headless CLI mode and scan the given path(s)
    #[arg(long = "scan", value_name = "PATH", num_args = 1..)]
    pub scan: Vec<String>,

    /// Export UTF-8 BOM CSV report (Excel compatible)
    #[arg(long = "export-csv", value_name = "FILE")]
    pub export_csv: Option<PathBuf>,

    /// Export WizTree-compatible CSV report
    #[arg(long = "export-wiztree-csv", value_name = "FILE")]
    pub export_wiztree_csv: Option<PathBuf>,

    /// Export JSON report
    #[arg(long = "export-json", value_name = "FILE")]
    pub export_json: Option<PathBuf>,

    /// Export self-contained HTML report
    #[arg(long = "export-html", value_name = "FILE")]
    pub export_html: Option<PathBuf>,

    /// Save compact .cdsnap snapshot file
    #[arg(long = "save-snapshot", value_name = "FILE")]
    pub save_snapshot: Option<PathBuf>,

    /// Exclude glob pattern(s) during scan (repeatable)
    #[arg(long = "exclude", value_name = "GLOB")]
    pub exclude: Vec<String>,

    /// Internal guard flag preventing infinite UAC relaunch loops
    #[arg(long = "elevated-relaunch", hide = true)]
    pub elevated_relaunch: bool,
}

impl CliArgs {
    pub fn is_headless(&self) -> bool {
        !self.scan.is_empty()
            || self.export_csv.is_some()
            || self.export_wiztree_csv.is_some()
            || self.export_json.is_some()
            || self.export_html.is_some()
            || self.save_snapshot.is_some()
    }
}

pub fn should_attach_console(args: &[OsString]) -> bool {
    args.iter().skip(1).any(|arg| {
        let s = arg.to_string_lossy();
        matches!(
            s.as_ref(),
            "--scan"
                | "--export-csv"
                | "--export-wiztree-csv"
                | "--export-json"
                | "--export-html"
                | "--save-snapshot"
                | "--help"
                | "-h"
                | "--version"
                | "-V"
        ) || s.starts_with("--scan=")
            || s.starts_with("--export-csv=")
            || s.starts_with("--export-wiztree-csv=")
            || s.starts_with("--export-json=")
            || s.starts_with("--export-html=")
            || s.starts_with("--save-snapshot=")
    })
}

pub fn run_headless(args: &CliArgs) -> CoreResult<()> {
    let targets: Vec<String> = args
        .scan
        .iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    if targets.is_empty() {
        return Err(CoreError::InvalidInput(
            "--scan <PATH> is required when running in headless mode".into(),
        ));
    }

    let exclude_patterns: Vec<String> = args
        .exclude
        .iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();

    let opts = ScanOptions {
        targets: targets.clone(),
        prefer_mft: true,
        exclude_patterns,
    };

    let started = Instant::now();
    let store = scan_targets(&opts, &ScanCancelToken::new(), |_| {})?;
    let elapsed_ms = started.elapsed().as_millis();

    let root = store.root_id();
    let root_node = store.node(root);

    if let Some(path) = args.export_csv.as_deref() {
        export_scan(&store, root, ExportFormat::CsvExcelBom, Some(path))?;
        println!("exported csv: {}", path.display());
    }
    if let Some(path) = args.export_wiztree_csv.as_deref() {
        export_scan(&store, root, ExportFormat::WizTreeCsv, Some(path))?;
        println!("exported wiztree csv: {}", path.display());
    }
    if let Some(path) = args.export_json.as_deref() {
        export_scan(&store, root, ExportFormat::Json, Some(path))?;
        println!("exported json: {}", path.display());
    }
    if let Some(path) = args.export_html.as_deref() {
        export_scan(&store, root, ExportFormat::HtmlReport, Some(path))?;
        println!("exported html: {}", path.display());
    }
    if let Some(path) = args.save_snapshot.as_deref() {
        save_snapshot(&store, path, false)?;
        println!("saved snapshot: {}", path.display());
    }

    println!(
        "cuadisk: scanned [{}] ({:?}) — {} files, {} folders, {} logical bytes, {} allocated bytes in {} ms",
        targets.join(", "),
        store.scan_mode(),
        root_node.file_count,
        root_node.folder_count,
        root_node.logical_size,
        root_node.allocated_size,
        elapsed_ms
    );

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gui_targets_and_elevated_relaunch_guard() {
        let args = CliArgs::try_parse_from(["cuadisk", r"D:\Projects", r"E:\Backups"]).unwrap();
        assert!(!args.is_headless());
        assert!(!args.elevated_relaunch);
        assert_eq!(args.targets, vec![r"D:\Projects", r"E:\Backups"]);

        let relaunched =
            CliArgs::try_parse_from(["cuadisk", "--elevated-relaunch", r"C:\"]).unwrap();
        assert!(relaunched.elevated_relaunch);
        assert!(!relaunched.is_headless());
        assert_eq!(relaunched.targets, vec![r"C:\"]);
    }

    #[test]
    fn parses_headless_scan_and_export_flags_with_excludes() {
        let args = CliArgs::try_parse_from([
            "cuadisk",
            "--scan",
            r"D:\work",
            "--export-json",
            "out.json",
            "--export-csv",
            "out.csv",
            "--export-wiztree-csv",
            "wt.csv",
            "--export-html",
            "report.html",
            "--save-snapshot",
            "snap.cdsnap",
            "--exclude",
            "node_modules",
            "--exclude",
            "*.tmp",
        ])
        .unwrap();

        assert!(args.is_headless());
        assert_eq!(args.scan, vec![r"D:\work"]);
        assert_eq!(args.export_json.as_deref(), Some(std::path::Path::new("out.json")));
        assert_eq!(args.export_csv.as_deref(), Some(std::path::Path::new("out.csv")));
        assert_eq!(
            args.export_wiztree_csv.as_deref(),
            Some(std::path::Path::new("wt.csv"))
        );
        assert_eq!(
            args.export_html.as_deref(),
            Some(std::path::Path::new("report.html"))
        );
        assert_eq!(
            args.save_snapshot.as_deref(),
            Some(std::path::Path::new("snap.cdsnap"))
        );
        assert_eq!(args.exclude, vec!["node_modules", "*.tmp"]);
    }

    #[test]
    fn console_attachment_triggers_only_for_cli_flags() {
        assert!(!should_attach_console(&[OsString::from("cuadisk.exe")]));
        assert!(!should_attach_console(&[
            OsString::from("cuadisk.exe"),
            OsString::from(r"D:\Projects"),
        ]));
        assert!(!should_attach_console(&[
            OsString::from("cuadisk.exe"),
            OsString::from("--elevated-relaunch"),
            OsString::from(r"C:\"),
        ]));
        assert!(should_attach_console(&[
            OsString::from("cuadisk.exe"),
            OsString::from("--scan"),
            OsString::from("docs"),
        ]));
        assert!(should_attach_console(&[
            OsString::from("cuadisk.exe"),
            OsString::from("--help"),
        ]));
    }

    #[test]
    fn run_headless_scans_directory_respects_excludes_and_writes_outputs() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::write(data_dir.join("keep.txt"), b"hello world").unwrap();
        std::fs::write(data_dir.join("skip.tmp"), b"ignored payload").unwrap();

        let json_out = tmp.path().join("out.json");
        let snap_out = tmp.path().join("out.cdsnap");

        let args = CliArgs::try_parse_from([
            "cuadisk",
            "--scan",
            &data_dir.to_string_lossy(),
            "--export-json",
            &json_out.to_string_lossy(),
            "--save-snapshot",
            &snap_out.to_string_lossy(),
            "--exclude",
            "*.tmp",
        ])
        .unwrap();

        run_headless(&args).unwrap();
        let json_text = std::fs::read_to_string(&json_out).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json_text).unwrap();
        assert_eq!(parsed["totalFiles"], 1);
        assert!(json_text.contains("keep.txt"));
        assert!(!json_text.contains("skip.tmp"));
        assert!(snap_out.exists());
    }
}
