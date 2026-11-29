//! adb 无线调试 —— Rust 原生实现，替代 bat/wifi.bat。
//!
//! 原脚本逻辑（GBK 编码的 63 行 bat）：
//!   1. `adb shell ip addr show wlan0` 找 `inet ` 行
//!   2. 找不到则退回 `adb shell ip addr show` 任意接口
//!   3. 取第 2 个 token（形如 192.168.1.5/24），去掉掩码
//!   4. `adb tcpip 5555` + `adb connect <ip>:5555`
//!
//! 这里把每一步的 stdout/stderr 逐行送到日志面板，失败时返回明确错误。

use crate::runner::Stream;

/// 执行 adb 命令，返回 (stdout, stderr, 是否成功)，输出逐行回调。
fn adb<F>(args: &[&str], emit: &F) -> Result<(String, String, bool), String>
where
    F: Fn(Stream, &str),
{
    emit(Stream::Out, &format!("> adb {}", args.join(" ")));
    let output = std::process::Command::new("adb")
        .args(args)
        .output()
        .map_err(|e| {
            format!("启动 adb 失败：{e}。请确认 adb 在 PATH 中，且设备已通过 USB 连接")
        })?;
    let out = String::from_utf8_lossy(&output.stdout).into_owned();
    let err = String::from_utf8_lossy(&output.stderr).into_owned();
    for line in out.lines().chain(err.lines()) {
        if !line.trim().is_empty() {
            emit(Stream::Out, line);
        }
    }
    Ok((out, err, output.status.success()))
}

/// 从 `ip addr show` 输出里提取第一个 IPv4 地址（去掉 `/24` 掩码）。
fn parse_inet(text: &str) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("inet ") {
            continue;
        }
        // 形如 "inet 192.168.1.5/24 brd ... scope global wlan0"
        let addr = trimmed.split_whitespace().nth(1)?;
        let ip = addr.split('/').next().unwrap_or(addr);
        let parts: Vec<&str> = ip.split('.').collect();
        if parts.len() == 4
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        {
            return Some(ip.to_string());
        }
    }
    None
}

/// 完整流程：取设备 IP → tcpip 5555 → connect。
pub fn connect_wifi<F>(emit: &F) -> Result<(), String>
where
    F: Fn(Stream, &str),
{
    // 1) 优先 wlan0
    let (wlan_out, _, _) = adb(&["shell", "ip", "addr", "show", "wlan0"], emit)?;
    let ip = parse_inet(&wlan_out)
        // 2) 回退到任意接口
        .or_else(|| {
            let (out, _, _) = adb(&["shell", "ip", "addr", "show"], emit).ok()?;
            parse_inet(&out)
        })
        .ok_or_else(|| {
            "无法获取设备 IP：请确认设备已通过 USB 连接、已开启 WiFi，且 adb devices 能看到设备"
                .to_string()
        })?;

    emit(Stream::Out, &format!("设备 IP: {ip}"));

    // 3) 切换 TCP 端口
    let (_, _, ok) = adb(&["tcpip", "5555"], emit)?;
    if !ok {
        return Err("adb tcpip 5555 失败，请检查设备是否允许 TCP 调试".to_string());
    }

    // 4) 连接
    let target = format!("{ip}:5555");
    let (connect_out, connect_err, ok) = adb(&["connect", &target], emit)?;
    if !ok && !connect_out.contains("connected") && !connect_err.contains("connected") {
        return Err(format!("adb connect {target} 失败"));
    }

    emit(
        Stream::Out,
        "已切换到无线调试，现在可以拔掉 USB 线了。",
    );
    Ok(())
}
