//! 龙芯 LoongArch64 / 麒麟 Qt 构建 —— Rust 原生的外层编排。
//!
//! 原来由 build_loongarch_d.sh 完成的工作，这里逐项用 Rust 实现：
//!   · Docker CLI 探测、daemon 验证、容器启动/创建（含 binfmt 自愈）
//!   · 只读挂载校验、源码同步到容器工作副本
//!   · 容器内构建（内层 bash 经 stdin 传入，见 loongarch_scripts.rs）
//!   · 产物回传仓库与发布包
//!
//! 内层构建必须是 bash（cmake/make/moc/rcc），无法原生化，因此按分层方案
//! 把脚本内容编译进 exe，运行时流式写入 `docker exec -i` 的 stdin。
//!
//! 所有输出通过 `emit` 回调送到 GUI 日志面板；环境不满足时返回 Err，
//! 由调用方决定是否弹窗。

use crate::loongarch_scripts::{INNER_SCRIPT, QT_CMAKELISTS_TEMPLATE};
use std::io::Write;
use std::sync::Arc;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CONTAINER: &str = "kylin-build";
const IMAGE: &str = "kylin-dev:v2";
const SRC_ROOT: &str = "/work/dsrc";
const MOUNT_ROOT: &str = "/work/host";
const ARCH_TAG: &str = "loongarch64";
const QT_PREFIX: &str = "/usr/lib64/cmake/Qt5";

/// 宿主源码默认位置（与 shell 版一致）。
const DEFAULT_HOST_SDK: &str = "D:/git/oxi/oxiscansdk/oxiscansdk";
const DEFAULT_HOST_QT: &str = "D:/git/oxi/oxiscansdk/oxiscansdk_qt";
const DEFAULT_HOST_3RD: &str = "D:/git/3rd";
const DEFAULT_PKG_DIR: &str = "D:/GSerSDKLib/scanSDK/OXi_FP_SDK_v2.0.1.9";

/// 构建选项。GUI 只需改 clean/jobs 等少数项，其余走默认值。
#[derive(Clone, Debug)]
pub struct LoongOptions {
    pub clean: bool,
    pub jobs: u32,
    pub build_type: String,
    pub host_sdk: PathBuf,
    pub host_qt: PathBuf,
    pub host_3rd: PathBuf,
    pub pkg_dir: PathBuf,
}

impl Default for LoongOptions {
    fn default() -> Self {
        Self {
            clean: false,
            jobs: 1,
            build_type: "Release".to_string(),
            host_sdk: PathBuf::from(DEFAULT_HOST_SDK),
            host_qt: PathBuf::from(DEFAULT_HOST_QT),
            host_3rd: PathBuf::from(DEFAULT_HOST_3RD),
            pkg_dir: PathBuf::from(DEFAULT_PKG_DIR),
        }
    }
}

/// 把 Windows 路径转成 docker.exe 能识别的形式（Git Bash 下原本靠 cygpath -m）。
fn docker_path(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    s
}

/// 日志输出回调。GUI 传闭包把行送进日志面板。
pub type Emit = dyn Fn(&str) + Send + Sync;

/// 龙芯构建器：持有 docker 路径与选项，按步骤执行。
pub struct LoongBuilder {
    docker: String,
    opts: LoongOptions,
    emit: Arc<Emit>,
    cancelled: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl LoongBuilder {
    /// 带取消检查的构造器：cancelled 在各阶段之间被调用。
    pub fn new_with_cancel(
        opts: LoongOptions,
        emit: Arc<Emit>,
        cancelled: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Result<Self, String> {
        let docker = Self::find_docker().ok_or_else(|| {
            "找不到 docker CLI。请确认 Docker Desktop 已安装，或用 DOCKER 环境变量指定 docker.exe 路径".to_string()
        })?;
        Ok(Self {
            docker,
            opts,
            emit,
            cancelled,
        })
    }

    /// 检查取消标志，返回 Err 让流程中止。
    fn check_cancel(&self) -> Result<(), String> {
        if (self.cancelled)() {
            Err("已取消".to_string())
        } else {
            Ok(())
        }
    }

    fn log(&self, msg: &str) {
        (self.emit)(msg);
    }

    /// 执行 docker 命令，返回 (stdout, stderr, 成功与否)。
    /// 显式清掉代理环境变量——Docker Desktop 的本地命名管道走代理会挂起。
    fn docker(&self, args: &[&str]) -> Result<(String, String, bool), String> {
        let out = Command::new(&self.docker)
            .args(args)
            .env_remove("http_proxy")
            .env_remove("https_proxy")
            .env_remove("no_proxy")
            .output()
            .map_err(|e| format!("执行 docker {} 失败：{e}", args.first().copied().unwrap_or("")))?;
        Ok((
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
            out.status.success(),
        ))
    }

    /// 容器内执行 bash -c（对应 shell 版的 dx()）。
    fn dx(&self, script: &str) -> Result<(String, String, bool), String> {
        self.docker(&["exec", CONTAINER, "bash", "-c", script])
    }

    /// 查找 docker CLI：环境变量 → PATH → Docker Desktop 默认位置。
    fn find_docker() -> Option<String> {
        if let Ok(p) = std::env::var("DOCKER") {
            if !p.is_empty() && Path::new(&p).is_file() {
                return Some(p);
            }
        }
        // PATH 查找
        if let Some(paths) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&paths) {
                for name in ["docker.exe", "docker"] {
                    let candidate = dir.join(name);
                    if candidate.is_file() {
                        return Some(candidate.to_string_lossy().into_owned());
                    }
                }
            }
        }
        // Docker Desktop 默认位置
        if let Ok(up) = std::env::var("USERPROFILE") {
            let candidate = Path::new(&up)
                .join("AppData/Local/Programs/DockerDesktop/resources/bin/docker.exe");
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
        None
    }

    fn container_running(&self) -> Result<bool, String> {
        let (out, _, ok) = self.docker(&["ps", "--format", "{{.Names}}"])?;
        if !ok {
            return Ok(false);
        }
        Ok(out.lines().any(|l| l.trim() == CONTAINER))
    }

    fn container_exists(&self) -> Result<bool, String> {
        let (out, _, ok) = self.docker(&["ps", "-a", "--format", "{{.Names}}"])?;
        if !ok {
            return Ok(false);
        }
        Ok(out.lines().any(|l| l.trim() == CONTAINER))
    }

    fn register_binfmt(&self) {
        self.log("注册 QEMU loong64 binfmt ...");
        let (_, _, ok) = self
            .docker(&[
                "run",
                "--rm",
                "--privileged",
                "tonistiigi/binfmt:latest",
                "--install",
                "linux/loong64",
            ])
            .unwrap_or((String::new(), String::new(), false));
        if ok {
            self.log("binfmt 注册完成");
        } else {
            self.log("[WARN] binfmt 注册失败（若容器此前可运行可忽略）");
        }
    }

    fn ensure_container(&self) -> Result<(), String> {
        if self.container_running()? {
            self.log(&format!("容器 {CONTAINER} 已在运行"));
            return Ok(());
        }
        if self.container_exists()? {
            self.log(&format!("启动已存在的容器 {CONTAINER}"));
            let _ = self.docker(&["start", CONTAINER]);
            if self.container_running()? {
                return Ok(());
            }
            self.log("[WARN] 容器启动后立即退出，通常是 binfmt 丢失 → 重新注册并重试");
            self.register_binfmt();
            let _ = self.docker(&["start", CONTAINER]);
            if !self.container_running()? {
                return Err(format!("容器 {CONTAINER} 无法启动"));
            }
            return Ok(());
        }

        self.log(&format!(
            "容器不存在，创建 {CONTAINER}（镜像 {IMAGE}，只读挂载宿主源码）"
        ));
        let (_, _, exists) = self.docker(&["image", "inspect", IMAGE])?;
        if !exists {
            return Err(format!(
                "镜像 {IMAGE} 不存在，请先手动执行：docker pull {IMAGE}"
            ));
        }
        self.register_binfmt();
        let platform = format!("linux/{ARCH_TAG}");
        let mount_sdk = format!(
            "{}:{}/oxiscansdk:ro",
            docker_path(&self.opts.host_sdk),
            MOUNT_ROOT
        );
        let mount_qt = format!(
            "{}:{}/oxiscansdk_qt:ro",
            docker_path(&self.opts.host_qt),
            MOUNT_ROOT
        );
        let mount_3rd = format!(
            "{}:{}/3rd:ro",
            docker_path(&self.opts.host_3rd),
            MOUNT_ROOT
        );
        let (_, err, ok) = self.docker(&[
            "run",
            "-d",
            "--name",
            CONTAINER,
            "--platform",
            &platform,
            "-v",
            &mount_sdk,
            "-v",
            &mount_qt,
            "-v",
            &mount_3rd,
            IMAGE,
            "sleep",
            "infinity",
        ])?;
        if !ok {
            return Err(format!("创建容器失败：{}", err.trim()));
        }
        if !self.container_running()? {
            return Err(format!("容器 {CONTAINER} 未进入运行状态"));
        }
        Ok(())
    }

    /// 宿主侧环境预检（对应 shell 版的 precheck()）。
    pub fn precheck(&self) -> Result<(), String> {
        self.log(&format!("docker: {}", self.docker));
        let (out, err, ok) = self.docker(&[
            "version",
            "--format",
            "server={{.Server.Version}}",
        ])?;
        if !ok {
            return Err(format!(
                "Docker daemon 不可用：{}。请先启动 Docker Desktop",
                err.trim()
            ));
        }
        self.log(&format!("Docker daemon: {}", out.trim()));

        // 模板来自编译期嵌入（不再依赖磁盘上的 .sh 目录）
        if QT_CMAKELISTS_TEMPLATE.is_empty() {
            return Err("Qt CMakeLists 模板未嵌入".to_string());
        }
        for (label, dir) in [
            ("SDK", &self.opts.host_sdk),
            ("Qt", &self.opts.host_qt),
            ("3rd", &self.opts.host_3rd),
        ] {
            if !dir.is_dir() {
                return Err(format!("缺少{label}宿主目录：{}", dir.display()));
            }
        }
        if !self.opts.host_sdk.join("base/src").is_dir() {
            return Err(format!(
                "SDK 源码目录不存在：{}",
                self.opts.host_sdk.join("base/src").display()
            ));
        }
        if !self.opts.host_qt.join("src").is_dir() {
            return Err(format!(
                "Qt demo 源码目录不存在：{}",
                self.opts.host_qt.join("src").display()
            ));
        }
        for sub in ["libusb-1.0.27", "libuvc0.7", "lzma"] {
            let d = self.opts.host_3rd.join(sub);
            if !d.is_dir() {
                return Err(format!("缺少 3rd 子目录：{}", d.display()));
            }
        }
        for so in [
            self.opts
                .host_3rd
                .join("libusb-1.0.27/lib/Linux/loongarch64/libusb1.0.so"),
            self.opts
                .host_3rd
                .join("libuvc0.7/lib/Linux/loongarch64/libuvc0.7.so"),
        ] {
            if !so.is_file() {
                return Err(format!("缺少预编译库：{}", so.display()));
            }
        }
        self.log("宿主环境预检通过");
        Ok(())
    }

    /// 容器内工具链预检。
    pub fn precheck_container_tools(&self) -> Result<(), String> {
        self.log("检查容器内编译工具链");
        for tool in [
            "cmake",
            "make",
            "c++",
            "/usr/lib64/qt5/bin/moc.real",
            "/usr/lib64/qt5/bin/rcc.real",
        ] {
            let (_, _, ok) = self.dx(&format!(
                "command -v {tool} >/dev/null 2>&1 || [ -x {tool} ]"
            ))?;
            if !ok {
                return Err(format!(
                    "容器内缺少编译工具：{tool}（请检查镜像 {IMAGE} 是否完整）"
                ));
            }
        }
        let (arch, _, ok) = self.dx("uname -m")?;
        if !ok || !arch.to_ascii_lowercase().contains("loong") {
            return Err(format!(
                "容器架构不是 LoongArch64，当前：{}",
                arch.trim()
            ));
        }
        self.log("容器内编译工具链齐备");
        Ok(())
    }

    fn check_mounts(&self) -> Result<(), String> {
        let probe = format!(
            "{MOUNT_ROOT}/oxiscansdk/CMakeLists.txt {MOUNT_ROOT}/oxiscansdk_qt/CMakeLists.txt {MOUNT_ROOT}/3rd/lzma"
        );
        let (_, _, ok) = self.dx(&format!("ls -d {probe} >/dev/null 2>&1"))?;
        if ok {
            self.log(&format!("宿主源码只读挂载就绪：{MOUNT_ROOT}"));
            return Ok(());
        }
        self.log(&format!(
            "容器 {CONTAINER} 缺少源码挂载（旧容器）→ 重建以启用挂载"
        ));
        self.log("注意：会丢弃容器内构建缓存，下次构建需全量编译（约 11 分钟）");
        let _ = self.docker(&["rm", "-f", CONTAINER]);
        self.ensure_container()?;
        let (_, _, ok) = self.dx(&format!("ls -d {probe} >/dev/null 2>&1"))?;
        if !ok {
            return Err("源码挂载未就绪，请检查 Docker Desktop 的 D 盘文件共享设置".to_string());
        }
        self.log(&format!("宿主源码只读挂载就绪：{MOUNT_ROOT}"));
        Ok(())
    }

    fn sync_sources(&self) -> Result<(), String> {
        self.log(&format!(
            "从只读挂载点同步源码到容器工作副本 {SRC_ROOT}（容器内本地拷贝）"
        ));
        let (_, _, ok) = self.dx(&format!("mkdir -p {SRC_ROOT}"))?;
        if !ok {
            return Err("容器内创建工作目录失败".to_string());
        }
        // 龙芯版 OpenCV/ONNX 就位（真机编译回传到 3rd）时自动包含算法源码并同步
        // 对应 3rd 子目录，FAPAlgo 随 SDK 一起编译；否则排除算法源码，跳过 FAPAlgo。
        let (_, _, has_loong_ocv) = self.dx(&format!(
            "test -f {MOUNT_ROOT}/3rd/libOpenCV460/lib/Linux/loongarch64/libopencv_world.so"
        ))?;
        let (algo_excludes, algo_subs): (&str, &[&str]) = if has_loong_ocv {
            self.log("检测到龙芯版 OpenCV/ONNX → 包含算法源码（将编译 FAPAlgo）");
            (
                "",
                &[
                    "libOpenCV460/include",
                    "libOpenCV460/lib/Linux/loongarch64",
                    "onnxruntime-1.25.1/include",
                    "onnxruntime-1.25.1/lib/Linux/loongarch64",
                ],
            )
        } else {
            self.log("未检测到龙芯版 OpenCV/ONNX → 排除算法源码，FAPAlgo 跳过");
            (
                "--exclude='./libAI/src' --exclude='./libAI/ocv46' --exclude='./libTraditional/src'",
                &[],
            )
        };
        for name in ["oxiscansdk", "oxiscansdk_qt"] {
            let excludes = if name == "oxiscansdk" {
                format!("--exclude='./.git' --exclude='./cmake-build-*' {algo_excludes}")
            } else {
                "--exclude='./.git' --exclude='./cmake-build-*'".to_string()
            };
            let script = format!(
                "rm -rf {SRC_ROOT}/{name} && mkdir -p {SRC_ROOT}/{name} && \
                 tar -C {MOUNT_ROOT}/{name} {excludes} \
                 -cf - . | tar -C {SRC_ROOT}/{name} -xf -"
            );
            let (_, err, ok) = self.dx(&script)?;
            if !ok {
                return Err(format!("同步 {name} 失败：{}", err.trim()));
            }
        }
        let mut third_subs: Vec<&str> = vec!["libusb-1.0.27", "libuvc0.7", "lzma"];
        third_subs.extend_from_slice(&algo_subs);
        for sub in third_subs {
            let script = format!(
                "rm -rf {SRC_ROOT}/3rd/{sub} && mkdir -p {SRC_ROOT}/3rd/{sub} && \
                 cp -a {MOUNT_ROOT}/3rd/{sub}/. {SRC_ROOT}/3rd/{sub}/"
            );
            let (_, err, ok) = self.dx(&script)?;
            if !ok {
                return Err(format!("同步 3rd/{sub} 失败：{}", err.trim()));
            }
        }
        let (_, _, ok) = self.dx(&format!(
            "ls {SRC_ROOT}/oxiscansdk/CMakeLists.txt {SRC_ROOT}/oxiscansdk_qt/CMakeLists.txt >/dev/null 2>&1"
        ))?;
        if !ok {
            return Err("源码同步失败".to_string());
        }

        // 模板来自编译期嵌入：写到临时文件，再 docker cp 进容器
        let tmp = std::env::temp_dir().join("OXiTools").join("CMakeLists.qt.loong.template");
        if let Some(parent) = tmp.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&tmp, QT_CMAKELISTS_TEMPLATE)
            .map_err(|e| format!("写临时模板失败：{e}"))?;
        let (_, err, ok) = self.docker(&[
            "cp",
            &docker_path(&tmp),
            &format!("{CONTAINER}:{SRC_ROOT}/CMakeLists.qt.loong.template"),
        ])?;
        if !ok {
            return Err(format!("模板拷贝失败：{}", err.trim()));
        }
        self.log("源码同步完成");
        Ok(())
    }

    /// 容器内构建：内层 bash 经 stdin 传入，输出逐行回调。
    fn build_in_container(&self) -> Result<(), String> {
        self.log("执行容器内构建（内层脚本由 exe 内嵌提供）");
        let clean = if self.opts.clean { "1" } else { "0" };
        let jobs = self.opts.jobs.to_string();
        let mut child = Command::new(&self.docker)
            .args([
                "exec",
                "-i",
                "-e",
                &format!("SRC_ROOT={SRC_ROOT}"),
                "-e",
                &format!("JOBS={jobs}"),
                "-e",
                &format!("BUILD_TYPE={}", self.opts.build_type),
                "-e",
                &format!("QT_PREFIX={QT_PREFIX}"),
                "-e",
                &format!("CLEAN={clean}"),
                "-e",
                &format!("ARCH_TAG={ARCH_TAG}"),
                CONTAINER,
                "bash",
                "-s",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_remove("http_proxy")
            .env_remove("https_proxy")
            .env_remove("no_proxy")
            .spawn()
            .map_err(|e| format!("启动容器内构建失败：{e}"))?;

        // 先把内层脚本写进 stdin，再关闭触发容器侧 bash 执行
        {
            let mut stdin = child.stdin.take().ok_or("无法取得 docker stdin")?;
            stdin
                .write_all(INNER_SCRIPT.as_bytes())
                .map_err(|e| format!("写入构建脚本失败：{e}"))?;
        }

        // 逐行读 stdout/stderr 送进日志面板
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let emit_out = Arc::clone(&self.emit);
        let emit_err = Arc::clone(&self.emit);
        let t_out = std::thread::spawn(move || {
            if let Some(r) = stdout {
                use std::io::BufRead;
                for line in std::io::BufReader::new(r).lines() {
                    if let Ok(l) = line {
                        emit_out(&l);
                    }
                }
            }
        });
        let t_err = std::thread::spawn(move || {
            if let Some(r) = stderr {
                use std::io::BufRead;
                for line in std::io::BufReader::new(r).lines() {
                    if let Ok(l) = line {
                        emit_err(&l);
                    }
                }
            }
        });
        let status = child.wait().map_err(|e| format!("等待构建结束失败：{e}"))?;
        let _ = t_out.join();
        let _ = t_err.join();
        if !status.success() {
            return Err(format!(
                "容器内构建失败（退出码 {}）",
                status.code().unwrap_or(-1)
            ));
        }
        self.log("容器内构建完成");
        Ok(())
    }

    /// 回传产物到仓库与发布包，对应 shell 版的 deploy_artifacts()。
    fn deploy_artifacts(&self) -> Result<(), String> {
        self.log("从容器分发产物到宿主目录");
        let exe_dirs = [
            self.opts.host_qt.join("loongarch64_build"),
            // GSER 打包目录已正名为 simpleQT（win_demo_from_qt=true）；龙芯“构建产物”
            // 回传包根 loongarch64_build（与 win_X64Demo 同级），不是 simpleQT 里。
            self.opts.pkg_dir.join("loongarch64_build"),
        ];
        let so_dirs = [
            self.opts.host_qt.join("loongarch64_build"),
            self.opts.host_qt.join("shared/Linux/loongarch64"),
            self.opts.pkg_dir.join("loongarch64_build"),
            self.opts.pkg_dir.join("simpleQT/shared/Linux/loongarch64"),
        ];
        let src_exe = format!("{SRC_ROOT}/build-loongarch64/qt/GSerQT_loongarch64");
        let src_demo = format!("{SRC_ROOT}/build-loongarch64/qt/GSerDemo_loongarch64");
        let src_so = format!("{SRC_ROOT}/oxiscansdk_qt/shared/Linux/loongarch64");

        for d in &exe_dirs {
            let _ = std::fs::create_dir_all(d);
            let target = d.join("GSerQT_loongarch64");
            let (_, err, ok) = self.docker(&[
                "cp",
                &format!("{CONTAINER}:{src_exe}"),
                &docker_path(&target),
            ])?;
            if !ok {
                return Err(format!(
                    "回传失败：{} → {}：{}",
                    src_exe,
                    d.display(),
                    err.trim()
                ));
            }
        }
        // GSerDemo 别名同样回传到所有 exe 目录（含发布包）
        for d in &exe_dirs {
            let _ = std::fs::create_dir_all(d);
            let (_, err, ok) = self.docker(&[
                "cp",
                &format!("{CONTAINER}:{src_demo}"),
                &docker_path(&d.join("GSerDemo_loongarch64")),
            ])?;
            if !ok {
                return Err(format!("回传 GSerDemo 失败：{} → {}：{}", src_demo, d.display(), err.trim()));
            }
        }
        for d in &so_dirs {
            let _ = std::fs::create_dir_all(d);
            for f in ["libFAP.so", "libusb1.0.so", "libuvc0.7.so"] {
                let target = d.join(f);
                let (_, err, ok) = self.docker(&[
                    "cp",
                    &format!("{CONTAINER}:{src_so}/{f}"),
                    &docker_path(&target),
                ])?;
                if !ok {
                    return Err(format!(
                        "回传失败：{} → {}：{}",
                        f,
                        d.display(),
                        err.trim()
                    ));
                }
            }
        }
        // 可选：算法库 libFAPAlgo.so 及其 OpenCV/ONNX 运行期依赖（启用算法时存在；
        // 未启用时容器里没有这些文件，自动跳过，不中断整包）。
        let optional_so = [
            "libFAPAlgo.so",
            "libopencv_world.so",
            "libopencv_world.so.4.6",
            "libopencv_world.so.4.6.0",
            "libonnxruntime.so",
            "libonnxruntime.so.1",
            "libonnxruntime.so.1.25.1",
            "libonnxruntime_providers_shared.so",
        ];
        let mut present: Vec<&str> = Vec::new();
        for f in optional_so {
            let (_, _, ok) = self.dx(&format!("test -f {src_so}/{f}"))?;
            if ok {
                present.push(f);
            }
        }
        if present.is_empty() {
            self.log("算法未启用（容器内无 libFAPAlgo.so），跳过 OpenCV/ONNX 依赖回传");
        } else {
            self.log(&format!("算法启用：额外回传{}", present.join(" ")));
            for d in &so_dirs {
                let _ = std::fs::create_dir_all(d);
                for f in &present {
                    let target = d.join(f);
                    let (_, err, ok) = self.docker(&[
                        "cp",
                        &format!("{CONTAINER}:{src_so}/{f}"),
                        &docker_path(&target),
                    ])?;
                    if !ok {
                        return Err(format!(
                            "回传失败：{} → {}：{}",
                            f,
                            d.display(),
                            err.trim()
                        ));
                    }
                }
            }
        }
        self.log("产物回传完成");
        Ok(())
    }

    /// 完整流程：预检 → 容器 → 挂载校验 → 同步 → 构建 → 回传。
    pub fn run(&self) -> Result<(), String> {
        self.precheck()?;
        self.check_cancel()?;
        self.ensure_container()?;
        self.check_cancel()?;
        self.check_mounts()?;
        self.precheck_container_tools()?;
        self.check_cancel()?;
        self.sync_sources()?;
        self.check_cancel()?;
        self.build_in_container()?;
        self.check_cancel()?;
        self.deploy_artifacts()?;
        self.log("龙芯构建全部完成");
        Ok(())
    }

    /// 只做环境检查，不构建不回传。
    pub fn check(&self) -> Result<(), String> {
        self.precheck()?;
        self.ensure_container()?;
        self.check_mounts()?;
        self.precheck_container_tools()?;
        self.log("预检完成（环境齐备，不构建、不回传）");
        Ok(())
    }
}


/// 无窗口环境检查（供 `--loong-check` 调用），返回进程退出码。
pub fn selftest_check() -> i32 {
    let emit: Arc<Emit> = Arc::new(|line: &str| println!("{line}"));
    match LoongBuilder::new_with_cancel(LoongOptions::default(), emit, Arc::new(|| false)) {
        Ok(b) => match b.check() {
            Ok(()) => {
                println!("\n龙芯环境检查通过。");
                0
            }
            Err(e) => {
                eprintln!("\n龙芯环境检查失败：{e}");
                1
            }
        },
        Err(e) => {
            eprintln!("\n龙芯环境检查失败：{e}");
            1
        }
    }
}
