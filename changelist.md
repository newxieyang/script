# BuildTools 修改清单（本次提交）

生成时间：2026-12-03

## 提交范围

本次提交为 BuildTools 增加**文件日志**能力：界面输出的每一行同步落盘，主日志超过 5MB 自动轮转归档。仅涉及 3 个文件，未包含其它无关改动。

## 1. 新增文件日志模块（`BuildTools/src/logger.rs`）

- `FileLogger`：在指定目录下写主日志 `OXi_buildTools.log`，每行格式 `HH:MM:SS [INFO|ERR] 文本`，与界面日志逐行一致。
- **大小轮转**：写入前若「当前大小 + 本行」超过 5MB，先把当前文件另存为 `OXi_buildTools_月-日-时-分.log`，再新建空主文件继续写。
- 同一分钟内多次轮转自动追加 `_2`、`_3` 后缀，不覆盖已有归档；空文件不误触发轮转（防止单行超阈值时反复 rename）。
- 时间戳用东八区 `月-日-时-分`，日期换算采用 Hinnant `civil_from_days` 算法，不引入 chrono 依赖。
- 写盘/轮转失败只打印到 stderr，绝不影响界面运行。
- 新增 4 个单元测试：日期换算、时间戳格式、超阈值轮转、空文件不轮转。

## 2. GUI 接入（`BuildTools/src/app.rs`）

- `Inner` 新增 `file_logger` 字段；`try_new()` 在 **exe 所在目录**创建日志（双击 release 版时日志就在 exe 旁，取不到 exe 路径才回退仓库根）。
- 启动引导行新增「日志文件: <完整路径>」，直接显示日志落盘位置，并把初始行一并写盘。
- `push()` / 新增的 `push_line()` 作为统一落盘入口：界面每写一行就同步落盘。
- `drain_runner()` 因 `runner` 的可变借用冲突，改为先把子进程/原生任务输出收进临时 vec，退出借用后再统一 `push_line()`，保证落盘与面板逐行同步。

## 3. 模块注册（`BuildTools/src/main.rs`）

- 新增 `mod logger;`。

## 验证记录

- `cargo test`：16/16 通过（含 4 个新增日志测试）。
- `cargo build --release`：构建成功。
- `--selftest`：全部通过，exit=0。
- 实机启动 release 版 exe，确认日志写入 `BuildTools/target/release/OXi_buildTools.log`，且界面首行打印了日志路径。
