//! Rust 实现 `ps/Get-SysConfig.ps1` 的本机软硬件信息采集。
//!
//! 采集口径与 PowerShell 版一致（8 个章节：系统概况 / CPU / 内存与插槽 /
//! 主板与 BIOS / 磁盘与分区 / 显卡与显示 / 网络 / 开发环境版本）：
//!   · 底层 CIM / Storage / NetAdapter 数据由一次 PowerShell 调用导出为 JSON，
//!     并在 Rust 侧解析、格式化、生成 Markdown（不依赖 wmi/reqwest 等新 crate）；
//!   · 开发环境工具版本由 Rust 直接并发调用各命令行工具获取；
//!   · 每项独立降级，单条命令失败不会中断整体采集。
//!
//! 输出同时用于「本机信息」界面的表格展示与「复制信息」按钮的 Markdown 文本。

use serde_json::{Value, json};
use std::process::{Command, Output};

/// 一块展示内容：界面按类型渲染，Markdown 按同样结构导出。
#[derive(Clone, Debug)]
pub enum Block {
    /// `### 标题`
    Heading(String),
    /// `**加粗行**`
    Bold(String),
    /// Markdown 表格
    Table {
        header: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    /// `_斜体说明_`
    Note(String),
    /// `- **标签**：值`
    Bullet { label: String, value: String },
}

#[derive(Clone, Debug)]
pub struct Section {
    pub title: String,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug)]
pub struct SysInfo {
    pub collected_at: String,
    pub computer: String,
    pub sections: Vec<Section>,
}

impl SysInfo {
    /// 生成与 `Get-SysConfig.ps1` 同格式的 Markdown 文本（供复制按钮使用）。
    pub fn to_markdown(&self) -> String {
        let mut out = Vec::new();
        out.push("# 本机配置信息（Windows）".to_string());
        out.push(String::new());
        out.push(format!(
            "> 采集时间：{} ｜ 计算机：{} ｜ 来源：OXiTools 本机信息",
            self.collected_at, self.computer
        ));
        for sec in &self.sections {
            out.push(String::new());
            out.push(format!("## {}", sec.title));
            out.push(String::new());
            for (bi, b) in sec.blocks.iter().enumerate() {
                // 与 Get-SysConfig.ps1 一致：表格和相邻段落之间留空行
                if bi > 0 && !matches!(b, Block::Heading(_)) {
                    let prev = &sec.blocks[bi - 1];
                    let prev_is_table = matches!(prev, Block::Table { .. });
                    let cur_is_table = matches!(b, Block::Table { .. });
                    let prev_is_heading = matches!(prev, Block::Heading(_));
                    if (prev_is_table || cur_is_table) && !prev_is_heading {
                        out.push(String::new());
                    }
                }
                match b {
                    Block::Heading(t) => {
                        out.push(format!("### {t}"));
                        out.push(String::new());
                    }
                    Block::Bold(t) => {
                        out.push(format!("**{}**", t.trim_matches('*')));
                    }
                    Block::Note(t) => out.push(format!("_{}_", t.trim_matches('_'))),
                    Block::Bullet { label, value } => {
                        out.push(format!("- **{label}**：{value}"));
                    }
                    Block::Table { header, rows } => {
                        out.push(format!("| {} |", header.join(" | ")));
                        out.push(format!(
                            "| {} |",
                            vec!["---"; header.len()].join(" | ")
                        ));
                        for r in rows {
                            let cells: Vec<String> = (0..header.len())
                                .map(|i| cell(r.get(i).map(|s| s.as_str()).unwrap_or("-")))
                                .collect();
                            out.push(format!("| {} |", cells.join(" | ")));
                        }
                    }
                }
            }
        }
        out.join("\n")
    }
}

fn cell(v: &str) -> String {
    let s = v.replace('|', "\\|");
    let s = s.replace(['\r', '\n'], " ");
    let s = s.trim();
    if s.is_empty() { "-".to_string() } else { s.to_string() }
}

fn table(header: &[&str], rows: Vec<Vec<String>>) -> Block {
    Block::Table {
        header: header.iter().map(|s| (*s).to_string()).collect(),
        rows,
    }
}

fn row(cols: &[&str]) -> Vec<String> {
    cols.iter().map(|s| (*s).to_string()).collect()
}

/// 隐藏子进程控制台窗口（发布版是 windows_subsystem=windows，不希望闪黑框）。
fn no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

fn output_text(out: Output) -> String {
    let mut s = String::from_utf8_lossy(&out.stdout).into_owned();
    if s.is_empty() {
        s = String::from_utf8_lossy(&out.stderr).into_owned();
    }
    s.trim_start_matches('\u{feff}').trim().to_string()
}

fn run_capture(program: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    no_window(&mut cmd);
    match cmd.output() {
        Ok(out) => {
            let s = output_text(out);
            if s.is_empty() { None } else { Some(s) }
        }
        Err(_) => None,
    }
}

/// 取命令输出的第一行非空文本（stdout 优先，其次 stderr，如 java -version / ssh -V）。
fn first_line(program: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    no_window(&mut cmd);
    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let first = text.lines().map(str::trim).find(|l| !l.is_empty());
    if let Some(l) = first {
        return Some(l.to_string());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    err.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
}

/// 执行一次 PowerShell 采集脚本并把 JSON 结果解析成 Value。
fn ps_json(script: &str) -> Option<Value> {
    let text = run_capture(
        "powershell",
        &[
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ],
    )?;
    serde_json::from_str(&text).ok()
}

/// 统一取 JSON 字段为字符串；null / 空串 / 缺失都显示为 `-`。
fn g(v: Option<&Value>, key: &str) -> String {
    let Some(v) = v else { return "-".to_string() };
    let Some(f) = v.get(key) else { return "-".to_string() };
    match f {
        Value::Null => "-".to_string(),
        Value::String(s) => cell(s),
        Value::Bool(b) => if *b { "True".into() } else { "False".into() },
        other => cell(&other.to_string()),
    }
}

fn g_or_empty(v: Option<&Value>, key: &str) -> String {
    let s = g(v, key);
    if s == "-" { String::new() } else { s }
}

/// PowerShell ConvertTo-Json 对单元素数组可能解包成对象，这里统一成 Vec。
fn arr<'a>(v: Option<&'a Value>) -> Vec<&'a Value> {
    match v {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(other) => vec![other],
        None => Vec::new(),
    }
}

fn first<'a>(v: Option<&'a Value>) -> Option<&'a Value> {
    arr(v).into_iter().next()
}

fn format_size(bytes: f64, digits: usize) -> String {
    if !bytes.is_finite() || bytes <= 0.0 {
        return "0 B".to_string();
    }
    const KIB: f64 = 1024.0;
    if bytes >= KIB.powi(4) {
        format!("{:.*} TB", digits, bytes / KIB.powi(4))
    } else if bytes >= KIB.powi(3) {
        format!("{:.*} GB", digits, bytes / KIB.powi(3))
    } else if bytes >= KIB.powi(2) {
        format!("{:.*} MB", digits, bytes / KIB.powi(2))
    } else if bytes >= KIB {
        format!("{:.*} KB", digits, bytes / KIB)
    } else {
        format!("{} B", bytes as u64)
    }
}

fn f64_of(v: Option<&Value>, key: &str) -> f64 {
    v.and_then(|x| x.get(key))
        .and_then(|x| x.as_f64())
        .unwrap_or(0.0)
}

fn u64_of(v: Option<&Value>, key: &str) -> u64 {
    v.and_then(|x| x.get(key))
        .and_then(|x| x.as_u64())
        .unwrap_or(0)
}

/// 解析 CIM DateTime（`yyyyMMddHHmmss.xxxxxx+offset`）或 PowerShell 的 `/Date(ms)/` 为 UTC Unix 秒。
fn cim_epoch(s: &str) -> Option<i64> {
    if let Some(rest) = s.strip_prefix("/Date(").and_then(|r| r.strip_suffix(")/")) {
        let ms: i64 = rest.split(['+', '-']).next()?.parse().ok()?;
        return Some(ms / 1000);
    }
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() < 14 {
        return None;
    }
    let n = |a: usize, b: usize| digits[a..b].parse::<i64>().ok();
    let (y, mo, d, h, mi, sec) = (n(0, 4)?, n(4, 6)?, n(6, 8)?, n(8, 10)?, n(10, 12)?, n(12, 14)?);
    // CIM 串尾 `+480` 表示本地相对 UTC 的分钟偏移
    let offset_min = s
        .split_once(['+', '-'])
        .and_then(|(_, tail)| tail.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse::<i64>().ok())
        .unwrap_or(0);
    let offset_min = if s.contains('-') && s.find('-').unwrap_or(0) > 14 {
        -offset_min
    } else {
        offset_min
    };
    let days = days_from_civil(y, mo as u32, d as u32);
    Some(days * 86_400 + h * 3600 + mi * 60 + sec - offset_min * 60)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i64 - 719468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

fn cim_date(v: Option<&Value>, key: &str) -> String {
    let raw = g_or_empty(v, key);
    if raw.is_empty() {
        return "-".to_string();
    }
    // PowerShell ConvertTo-Json 会把 CIM DateTime 序列化为 /Date(epoch_ms)/
    if raw.starts_with("/Date(") {
        if let Some(epoch) = cim_epoch(&raw) {
            let (y, m, d) = civil_from_days(epoch.div_euclid(86_400));
            return format!("{y:04}-{m:02}-{d:02}");
        }
    }
    let digits: String = raw.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 8 {
        format!("{}-{}-{}", &digits[0..4], &digits[4..6], &digits[6..8])
    } else if raw.contains('-') && raw.len() >= 10 {
        raw[..10].to_string()
    } else {
        cell(&raw)
    }
}

fn uptime_text(last_boot: Option<&Value>) -> String {
    let Some(raw) = last_boot.and_then(|o| o.get("LastBootUpTime")).and_then(|v| v.as_str()) else {
        return "-".to_string();
    };
    let Some(boot) = cim_epoch(raw) else { return "-".to_string() };
    let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
        return "-".to_string();
    };
    let secs = (now.as_secs() as i64 - boot).max(0);
    format!("{} 天 {} 小时 {} 分钟", secs / 86400, (secs % 86400) / 3600, (secs % 3600) / 60)
}

const MEM_TYPE_MAP: &[(i64, &str)] = &[
    (20, "DDR"), (21, "DDR2"), (22, "DDR2 FB-DIMM"), (24, "DDR3"),
    (26, "DDR4"), (27, "LPDDR"), (28, "LPDDR2"), (29, "LPDDR3"),
    (30, "LPDDR4"), (34, "DDR5"), (35, "LPDDR5"),
];

/// 一次调用 PowerShell 导出所有 CIM / Storage / NetAdapter 数据。
const COLLECTOR: &str = r#"
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
function Safe-Cim([string]$Class, [string]$Filter = '') {
  try {
    if ($Filter) { return ,@(Get-CimInstance -ClassName $Class -Filter $Filter -ErrorAction Stop) }
    return ,@(Get-CimInstance -ClassName $Class -ErrorAction Stop)
  } catch { return ,@() }
}
$d = [ordered]@{}
$os = @(Safe-Cim 'Win32_OperatingSystem')
$cs = @(Safe-Cim 'Win32_ComputerSystem')
$d.os = if ($os.Count) { $os[0] } else { $null }
$d.cs = if ($cs.Count) { $cs[0] } else { $null }
$d.tz = Safe-Cim 'Win32_TimeZone'
$d.cpus = Safe-Cim 'Win32_Processor'
$d.mems = Safe-Cim 'Win32_PhysicalMemory'
$d.memArray = Safe-Cim 'Win32_PhysicalMemoryArray'
$d.boards = Safe-Cim 'Win32_BaseBoard'
$d.bios = Safe-Cim 'Win32_BIOS'
$d.diskDrives = Safe-Cim 'Win32_DiskDrive'
$d.logicalDisks = Safe-Cim 'Win32_LogicalDisk' 'DriveType = 3'
$d.gpus = Safe-Cim 'Win32_VideoController'
$d.netAdaptersCim = Safe-Cim 'Win32_NetworkAdapter' 'NetEnabled = True'
$d.netConfigs = Safe-Cim 'Win32_NetworkAdapterConfiguration' 'IPEnabled = True'
$d.psVersion = $PSVersionTable.PSVersion.ToString()
$d.now = (Get-Date).ToString('yyyy-MM-dd HH:mm:ss')
$d.physicalDisks = try {
  @(Get-PhysicalDisk -ErrorAction Stop | ForEach-Object {
    [pscustomobject]@{
      DeviceId=$_.DeviceId; FriendlyName=$_.FriendlyName; MediaType=[string]$_.MediaType
      BusType=[string]$_.BusType; Size=$_.Size; HealthStatus=[string]$_.HealthStatus
      FirmwareVersion=[string]$_.FirmwareVersion
    }
  })
} catch { @() }
$d.volumes = try {
  @(Get-Volume -ErrorAction Stop | Where-Object { $_.DriveLetter -and $_.DriveType -eq 'Fixed' } | ForEach-Object {
    [pscustomobject]@{
      DriveLetter=[string]$_.DriveLetter; FileSystemLabel=[string]$_.FileSystemLabel
      FileSystem=[string]$_.FileSystem; Size=$_.Size; SizeRemaining=$_.SizeRemaining
      HealthStatus=[string]$_.HealthStatus
    }
  })
} catch { @() }
$rel = @()
try {
  foreach ($disk in @(Get-PhysicalDisk -ErrorAction Stop)) {
    try {
      $c = Get-StorageReliabilityCounter -PhysicalDisk $disk -ErrorAction Stop
      if ($c) {
        $rel += [pscustomobject]@{
          DeviceId=$c.DeviceId; PowerOnHours=$c.PowerOnHours; PowerCycleCount=$c.PowerCycleCount
          Temperature=$c.Temperature; Wear=$c.Wear; ReadErrorsTotal=$c.ReadErrorsTotal
        }
      }
    } catch {}
  }
} catch {}
$d.reliability = $rel
$d.netAdapters = try {
  @(Get-NetAdapter -ErrorAction Stop | Where-Object { $_.Status -eq 'Up' } | ForEach-Object {
    [pscustomobject]@{
      Name=$_.Name; InterfaceDescription=$_.InterfaceDescription; Status=[string]$_.Status
      LinkSpeed=[string]$_.LinkSpeed; MacAddress=$_.MacAddress
    }
  })
} catch { @() }
$d.nvidiaSmi = try { @(& nvidia-smi --query-gpu=name,memory.total,memory.used,driver_version --format=csv,noheader 2>$null) } catch { @() }
$d.publicIp = try {
  [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
  (Invoke-WebRequest -Uri 'https://api.ipify.org' -UseBasicParsing -TimeoutSec 6 -ErrorAction Stop).Content.Trim()
} catch { '' }
$d | ConvertTo-Json -Depth 6 -Compress
"#;

const DEV_TOOLS: &[(&str, &str, &[&str])] = &[
    ("dotnet SDK", "dotnet", &["--version"]),
    ("MSBuild", "msbuild", &["-version"]),
    ("cl (MSVC)", "cl", &["/Bv"]),
    ("gcc", "gcc", &["--version"]),
    ("g++", "g++", &["--version"]),
    ("cmake", "cmake", &["--version"]),
    ("ninja", "ninja", &["--version"]),
    ("Qt qmake", "qmake", &["-v"]),
    ("python", "python", &["--version"]),
    ("python3", "python3", &["--version"]),
    ("pip", "pip", &["--version"]),
    ("node", "node", &["--version"]),
    ("npm", "npm", &["--version"]),
    ("java", "java", &["-version"]),
    ("go", "go", &["version"]),
    ("rustc", "rustc", &["--version"]),
    ("cargo", "cargo", &["--version"]),
    ("git", "git", &["--version"]),
    ("docker", "docker", &["--version"]),
    ("nvcc (CUDA)", "nvcc", &["--version"]),
    ("ssh", "ssh", &["-V"]),
];

/// 并发探测开发工具版本，避免 21 条命令串行拖慢界面。
fn dev_tool_versions() -> Vec<(String, String)> {
    std::thread::scope(|scope| {
        let handles: Vec<_> = DEV_TOOLS
            .iter()
            .map(|(label, prog, args)| {
                scope.spawn(move || {
                    (
                        (*label).to_string(),
                        first_line(prog, args).unwrap_or_else(|| "_未安装或不在 PATH_".to_string()),
                    )
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| (String::new(), "-".to_string())))
            .collect()
    })
}

/// 采集全部信息；任何单项失败都会降级为 `-` 或提示行，整体不返回 Err。
pub fn collect() -> SysInfo {
    let data = ps_json(COLLECTOR).unwrap_or_else(|| json!({}));
    let os = first(data.get("os"));
    let cs = first(data.get("cs"));
    let tz = first(data.get("tz"));
    let computer = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "-".to_string());
    let collected_at = g_or_empty(Some(&data), "now");
    let collected_at = if collected_at.is_empty() {
        "未知时间".to_string()
    } else {
        collected_at
    };

    let mut sections = Vec::new();

    // 1. 系统概况
    {
        let version = g_or_empty(os, "Version");
        let build = g_or_empty(os, "BuildNumber");
        let ver = if version.is_empty() {
            "-".to_string()
        } else if build.is_empty() {
            version
        } else {
            format!("{version} (Build {build})")
        };
        let username = std::env::var("USERNAME").unwrap_or_default();
        let userdomain = std::env::var("USERDOMAIN").unwrap_or_default();
        let current_user = if username.is_empty() {
            "-".to_string()
        } else if userdomain.is_empty() {
            username.clone()
        } else {
            format!("{userdomain}\\{username}")
        };
        let model = format!("{} {}", g_or_empty(cs, "Manufacturer"), g_or_empty(cs, "Model"));
        let rows = vec![
            row(&["主机名", &computer]),
            row(&["操作系统", &g(os, "Caption")]),
            row(&["版本号", &ver]),
            row(&["系统架构", &g(os, "OSArchitecture")]),
            row(&["安装日期", &cim_date(os, "InstallDate")]),
            row(&["上次启动", &cim_date(os, "LastBootUpTime")]),
            row(&["已运行", &uptime_text(os)]),
            row(&["当前用户", &current_user]),
            row(&["登录名", &username]),
            row(&["计算机型号", cell(model.trim()).as_str()]),
            row(&["系统类型", &g(cs, "SystemType")]),
            row(&["工作组/域", &g(cs, "Domain")]),
            row(&["时区", &g(tz, "Caption")]),
            row(&["系统目录", &std::env::var("SystemRoot").unwrap_or_else(|_| "-".into())]),
            row(&["PowerShell", &g(Some(&data), "psVersion")]),
        ];
        sections.push(Section {
            title: "1. 系统概况".into(),
            blocks: vec![table(&["项目", "值"], rows)],
        });
    }

    // 2. CPU
    {
        let cpus = arr(data.get("cpus"));
        let mut blocks = Vec::new();
        if cpus.is_empty() {
            blocks.push(Block::Note("_未能读取 CPU 信息（WMI 不可用）_".into()));
        } else {
            let mut rows = Vec::new();
            let mut total_cores = 0u64;
            let mut total_logical = 0u64;
            for c in &cpus {
                let cores = u64_of(Some(c), "NumberOfCores");
                let logical = u64_of(Some(c), "NumberOfLogicalProcessors");
                total_cores += cores;
                total_logical += logical;
                rows.extend([
                    row(&["型号", &g(Some(c), "Name")]),
                    row(&["插槽", &g(Some(c), "SocketDesignation")]),
                    row(&["物理核数", &cores.to_string()]),
                    row(&["逻辑核数", &logical.to_string()]),
                    row(&["基础频率", &format!("{} MHz", u64_of(Some(c), "MaxClockSpeed"))]),
                    row(&["L2 缓存", &format_size(f64_of(Some(c), "L2CacheSize") * 1024.0, 0)]),
                    row(&["L3 缓存", &format_size(f64_of(Some(c), "L3CacheSize") * 1024.0, 0)]),
                    row(&["虚拟化固件启用", &g(Some(c), "VirtualizationFirmwareEnabled")]),
                    row(&["当前负载", &format!("{}%", u64_of(Some(c), "LoadPercentage"))]),
                ]);
            }
            rows.push(row(&[
                "合计",
                &format!("{total_cores} 物理核 / {total_logical} 逻辑核"),
            ]));
            blocks.push(table(&["项目", "值"], rows));
        }
        sections.push(Section { title: "2. CPU".into(), blocks });
    }

    // 3. 内存与插槽
    {
        let total_mem = f64_of(cs, "TotalPhysicalMemory");
        let free_bytes = f64_of(os, "FreePhysicalMemory") * 1024.0;
        let avail = if free_bytes > 0.0 {
            format!("{:.1} GB", free_bytes / 1_073_741_824.0)
        } else {
            "-".to_string()
        };
        let used_pct = if total_mem > 0.0 && free_bytes > 0.0 {
            format!("{:.1}%", (1.0 - free_bytes / total_mem) * 100.0)
        } else {
            "-".to_string()
        };
        let mut blocks = vec![table(
            &["项目", "值"],
            vec![
                row(&["总物理内存", &format_size(total_mem, 1)]),
                row(&["当前可用", &avail]),
                row(&["已用比例", &used_pct]),
            ],
        )];

        let mems = arr(data.get("mems"));
        if !mems.is_empty() {
            blocks.push(Block::Bold("内存条明细".into()));
            let mut rows = Vec::new();
            for (i, m) in mems.iter().enumerate() {
                let mtype = u64_of(Some(m), "SMBIOSMemoryType") as i64;
                let mtype_name = MEM_TYPE_MAP
                    .iter()
                    .find(|(k, _)| *k == mtype)
                    .map(|(_, v)| *v)
                    .unwrap_or("-");
                rows.push(row(&[
                    &format!("DIMM{}", i + 1),
                    &g(Some(m), "DeviceLocator"),
                    &format_size(f64_of(Some(m), "Capacity"), 0),
                    mtype_name,
                    &format!("{} MHz", u64_of(Some(m), "Speed")),
                    &format!("{} MHz", u64_of(Some(m), "ConfiguredClockSpeed")),
                    &g(Some(m), "Manufacturer"),
                    &g(Some(m), "PartNumber"),
                ]));
            }
            blocks.push(table(
                &["序号", "插槽", "容量", "类型", "标称频率", "实际频率", "厂商", "型号/PN"],
                rows,
            ));
            let slots = first(data.get("memArray"))
                .and_then(|a| a.get("MemoryDevices"))
                .and_then(|v| v.as_u64());
            let value = match slots {
                Some(n) => format!("已插 {} 条 / 共 {} 个插槽", mems.len(), n),
                None => format!("已插 {} 条", mems.len()),
            };
            blocks.push(Block::Bullet { label: "插槽使用".into(), value });
        }
        sections.push(Section { title: "3. 内存与插槽".into(), blocks });
    }

    // 4. 主板与 BIOS
    {
        let board = first(data.get("boards"));
        let bios = first(data.get("bios"));
        let rows = vec![
            row(&["主板厂商", &g(board, "Manufacturer")]),
            row(&["主板型号", &g(board, "Product")]),
            row(&["主板版本", &g(board, "Version")]),
            row(&["BIOS 厂商", &g(bios, "Manufacturer")]),
            row(&["BIOS 版本", &g(bios, "SMBIOSBIOSVersion")]),
            row(&["BIOS 日期", &cim_date(bios, "ReleaseDate")]),
            row(&["整机序列号", &g(bios, "SerialNumber")]),
        ];
        sections.push(Section {
            title: "4. 主板与 BIOS".into(),
            blocks: vec![table(&["项目", "值"], rows)],
        });
    }

    // 5. 磁盘与分区
    {
        let mut blocks = Vec::new();
        blocks.push(Block::Heading("5.1 物理磁盘".into()));
        let pd = arr(data.get("physicalDisks"));
        if !pd.is_empty() {
            let rows = pd.iter().map(|d| {
                row(&[
                    &g(Some(d), "DeviceId"),
                    &g(Some(d), "FriendlyName"),
                    &g(Some(d), "MediaType"),
                    &g(Some(d), "BusType"),
                    &format_size(f64_of(Some(d), "Size"), 1),
                    &g(Some(d), "HealthStatus"),
                    &g(Some(d), "FirmwareVersion"),
                ])
            }).collect();
            blocks.push(table(
                &["编号", "型号", "介质", "总线", "容量", "健康状态", "固件"],
                rows,
            ));
        } else {
            let disks = arr(data.get("diskDrives"));
            let rows: Vec<Vec<String>> = disks.iter().map(|d| {
                row(&[
                    &g(Some(d), "Model"),
                    &format_size(f64_of(Some(d), "Size"), 1),
                    &g(Some(d), "InterfaceType"),
                    &g(Some(d), "Status"),
                ])
            }).collect();
            if rows.is_empty() {
                blocks.push(Block::Note("_未能读取物理磁盘信息_".into()));
            } else {
                blocks.push(table(&["型号", "容量", "接口", "状态"], rows));
            }
        }

        blocks.push(Block::Heading("5.2 分区使用情况".into()));
        let vols = arr(data.get("volumes"));
        if !vols.is_empty() {
            let rows = vols.iter().map(|v| {
                let size = f64_of(Some(v), "Size");
                let remaining = f64_of(Some(v), "SizeRemaining");
                let pct = if size > 0.0 { (size - remaining) / size * 100.0 } else { 0.0 };
                row(&[
                    &format!("{}:", g(Some(v), "DriveLetter")),
                    &g(Some(v), "FileSystemLabel"),
                    &g(Some(v), "FileSystem"),
                    &format_size(size, 1),
                    &format_size(remaining, 1),
                    &format!("{pct:.1}%"),
                    &g(Some(v), "HealthStatus"),
                ])
            }).collect();
            blocks.push(table(
                &["盘符", "卷标", "文件系统", "总容量", "剩余", "使用率", "健康"],
                rows,
            ));
        } else {
            let disks = arr(data.get("logicalDisks"));
            let rows: Vec<Vec<String>> = disks.iter().map(|d| {
                let size = f64_of(Some(d), "Size");
                let free = f64_of(Some(d), "FreeSpace");
                let pct = if size > 0.0 { (size - free) / size * 100.0 } else { 0.0 };
                row(&[
                    &g(Some(d), "DeviceID"),
                    &g(Some(d), "VolumeName"),
                    &format_size(size, 1),
                    &format_size(free, 1),
                    &format!("{pct:.1}%"),
                ])
            }).collect();
            if rows.is_empty() {
                blocks.push(Block::Note("_未能读取分区信息_".into()));
            } else {
                blocks.push(table(&["盘符", "卷标", "总容量", "剩余", "使用率"], rows));
            }
        }

        blocks.push(Block::Heading("5.3 SSD / 磁盘可靠性（需管理员）".into()));
        let rel = arr(data.get("reliability"));
        if !rel.is_empty() {
            let rows = rel.iter().map(|r| {
                row(&[
                    &g(Some(r), "DeviceId"),
                    &format!("{} 小时", u64_of(Some(r), "PowerOnHours")),
                    &format!("{} 次", u64_of(Some(r), "PowerCycleCount")),
                    &g(Some(r), "Temperature"),
                    &format!("{}%", g(Some(r), "Wear").trim_end_matches('%')),
                    &g(Some(r), "ReadErrorsTotal"),
                ])
            }).collect();
            blocks.push(table(
                &["编号", "通电时长", "通电次数", "温度", "磨损", "读错误总计"],
                rows,
            ));
        } else {
            blocks.push(Block::Note(
                "_无数据：该硬盘不支持可靠性计数器，或需要以管理员身份运行程序_".into(),
            ));
        }
        sections.push(Section { title: "5. 磁盘与分区".into(), blocks });
    }

    // 6. 显卡与显示
    {
        let gpus = arr(data.get("gpus"));
        let mut blocks = Vec::new();
        let rows: Vec<Vec<String>> = gpus.iter().map(|gpu| {
            let res = match (gpu.get("CurrentHorizontalResolution").and_then(|v| v.as_u64()),
                             gpu.get("CurrentVerticalResolution").and_then(|v| v.as_u64())) {
                (Some(w), Some(h)) => format!("{w} x {h}"),
                _ => "-".to_string(),
            };
            let refresh = match gpu.get("CurrentRefreshRate").and_then(|v| v.as_u64()) {
                Some(r) => format!("{r} Hz"),
                None => "-".to_string(),
            };
            row(&[
                &g(Some(gpu), "Name"),
                &format_size(f64_of(Some(gpu), "AdapterRAM"), 1),
                &g(Some(gpu), "DriverVersion"),
                &cim_date(Some(gpu), "DriverDate"),
                &res,
                &refresh,
            ])
        }).collect();
        if rows.is_empty() {
            blocks.push(Block::Note("_未能读取显卡信息_".into()));
        } else {
            blocks.push(table(
                &["显卡", "显存(报告值)", "驱动版本", "驱动日期", "当前分辨率", "刷新率"],
                rows,
            ));
            blocks.push(Block::Note(
                "_说明：WMI 的 AdapterRAM 为 32 位字段，超过 4 GB 的显存会显示错误或截断，以下 nvidia-smi 数据更准确。_".into(),
            ));
        }
        blocks.push(Block::Bold("NVIDIA GPU（nvidia-smi 实测）".into()));
        let smi_lines = arr(data.get("nvidiaSmi"));
        let rows: Vec<Vec<String>> = smi_lines.iter().filter_map(|v| {
            let line = v.as_str()?.trim();
            if line.is_empty() { None } else {
                Some(line.split(',').map(|p| cell(p.trim())).collect())
            }
        }).collect();
        if rows.is_empty() {
            blocks.push(Block::Note("_未检测到 nvidia-smi 或无输出（未安装 NVIDIA 驱动或不在 PATH）_".into()));
        } else {
            blocks.push(table(&["GPU", "显存总量", "显存已用", "驱动版本"], rows));
        }
        sections.push(Section { title: "6. 显卡与显示".into(), blocks });
    }

    // 7. 网络
    {
        let mut blocks = Vec::new();
        blocks.push(Block::Heading("7.1 网卡".into()));
        let nics = arr(data.get("netAdapters"));
        if !nics.is_empty() {
            let rows = nics.iter().map(|n| {
                row(&[
                    &g(Some(n), "Name"),
                    &g(Some(n), "InterfaceDescription"),
                    &g(Some(n), "Status"),
                    &g(Some(n), "LinkSpeed"),
                    &g(Some(n), "MacAddress"),
                ])
            }).collect();
            blocks.push(table(&["名称", "描述", "状态", "速率", "MAC"], rows));
        } else {
            let nics_cim = arr(data.get("netAdaptersCim"));
            let rows: Vec<Vec<String>> = nics_cim.iter().map(|n| {
                let speed = g(Some(n), "Speed");
                let speed = if speed == "-" { speed } else { format!("{speed} bps") };
                row(&[&g(Some(n), "Name"), &g(Some(n), "MACAddress"), &speed])
            }).collect();
            if rows.is_empty() {
                blocks.push(Block::Note("_未能读取网卡信息_".into()));
            } else {
                blocks.push(table(&["名称", "MAC", "速率"], rows));
            }
        }

        blocks.push(Block::Heading("7.2 IP 与 DNS".into()));
        let configs = arr(data.get("netConfigs"));
        let rows: Vec<Vec<String>> = configs.iter().map(|c| {
            let ips = c.get("IPAddress").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let ipv4: Vec<String> = ips.iter().filter_map(|v| v.as_str())
                .filter(|s| s.starts_with(|ch: char| ch.is_ascii_digit()))
                .map(|s| s.to_string()).collect();
            let ipv6: Vec<String> = ips.iter().filter_map(|v| v.as_str())
                .filter(|s| s.contains(':'))
                .map(|s| s.to_string()).collect();
            let join = |v: &Vec<String>| if v.is_empty() { "-".to_string() } else { v.join(", ") };
            let gw = c.get("DefaultIPGateway").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let dns = c.get("DNSServerSearchOrder").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let gw = gw.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
            let dns = dns.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
            let dhcp = if c.get("DHCPEnabled").and_then(|v| v.as_bool()).unwrap_or(false) {
                "DHCP"
            } else {
                "静态"
            };
            row(&[
                &g(Some(c), "Description"),
                &join(&ipv4),
                &join(&ipv6),
                if gw.is_empty() { "-" } else { &gw },
                if dns.is_empty() { "-" } else { &dns },
                dhcp,
            ])
        }).collect();
        if rows.is_empty() {
            blocks.push(Block::Note("_未能读取 IP 配置_".into()));
        } else {
            blocks.push(table(&["接口", "IPv4", "IPv6", "默认网关", "DNS", "地址方式"], rows));
        }
        let pub_ip = g_or_empty(Some(&data), "publicIp");
        let pub_ip = if pub_ip.is_empty() {
            "未检测（无外网或查询失败）".to_string()
        } else if !pub_ip.chars().all(|c| c.is_ascii_hexdigit() || c == '.' || c == ':') {
            "未检测（返回内容异常）".to_string()
        } else {
            pub_ip
        };
        blocks.push(Block::Bullet { label: "公网出口 IP".into(), value: pub_ip });
        sections.push(Section { title: "7. 网络".into(), blocks });
    }

    // 8. 开发环境版本
    {
        let rows = dev_tool_versions()
            .into_iter()
            .map(|(k, v)| vec![k, v])
            .collect();
        sections.push(Section {
            title: "8. 开发环境版本".into(),
            blocks: vec![table(&["工具", "版本"], rows)],
        });
    }

    SysInfo { collected_at, computer, sections }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_size_units() {
        assert_eq!(format_size(0.0, 1), "0 B");
        assert_eq!(format_size(512.0, 1), "512 B");
        assert_eq!(format_size(1536.0, 1), "1.5 KB");
        assert_eq!(format_size(4.0 * 1024.0_f64.powi(3), 0), "4 GB");
        assert_eq!(format_size(31.7 * 1024.0_f64.powi(3), 1), "31.7 GB");
    }

    #[test]
    fn cim_date_handles_both_formats() {
        let v = json!({ "InstallDate": "/Date(1735177965000)/", "LastBootUpTime": "20261230080000.000000+480" });
        assert_eq!(cim_date(Some(&v), "InstallDate"), "2024-12-26");
        assert_eq!(cim_date(Some(&v), "LastBootUpTime"), "2026-12-30");
        assert_eq!(cim_date(Some(&v), "Missing"), "-");
    }

    #[test]
    fn cim_epoch_ms_date() {
        assert_eq!(cim_epoch("/Date(1735177965000)/"), Some(1_735_177_965));
    }

    #[test]
    fn markdown_wraps_notes_once() {
        let info = SysInfo {
            collected_at: "2026-12-30 10:00:00".into(),
            computer: "PC".into(),
            sections: vec![Section {
                title: "5. 磁盘与分区".into(),
                blocks: vec![
                    Block::Heading("5.3 SSD".into()),
                    Block::Note("_无数据_".into()),
                    Block::Bold("**NVIDIA GPU**".into()),
                ],
            }],
        };
        let md = info.to_markdown();
        assert!(md.contains("_无数据_"), "{md}");
        assert!(!md.contains("__无数据__"), "{md}");
        assert!(md.contains("**NVIDIA GPU**"), "{md}");
        assert!(!md.contains("****NVIDIA GPU****"), "{md}");
    }
}
