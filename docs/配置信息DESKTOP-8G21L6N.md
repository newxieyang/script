# 本机配置信息（Windows）

> 采集时间：2026-12-28 15:03:41 ｜ 计算机：DESKTOP-8G21L6N ｜ 输出文件：`配置信息.md`

## 1. 系统概况

| 项目 | 值 |
| --- | --- |
| 主机名 | DESKTOP-8G21L6N |
| 操作系统 | Microsoft Windows 11 专业版 |
| 版本号 | 10.0.26200 (Build 26200) |
| 系统架构 | 64 位 |
| 安装日期 | 2026-11-10 |
| 上次启动 | 2026-12-15 |
| 已运行 | 13 天 3 小时 57 分钟 |
| 当前用户 | IDOSYSTECH\yang.xie |
| 登录名 | yang.xie |
| 计算机型号 | LENOVO 83LY |
| 系统类型 | x64-based PC |
| 工作组/域 | Idosystech.local |
| 时区 | (UTC+08:00) Beijing, Chongqing, Hong Kong, Urumqi |
| 系统目录 | C:\Windows |
| PowerShell | 5.1.26100.9818 |

## 2. CPU

| 项目 | 值 |
| --- | --- |
| 型号 | 13th Gen Intel(R) Core(TM) i7-13650HX |
| 插槽 | U3E1 |
| 物理核数 | 14 |
| 逻辑核数 | 20 |
| 基础频率 | 2600 MHz |
| L2 缓存 | 12 MB |
| L3 缓存 | 24 MB |
| 虚拟化固件启用 | 否 |
| 当前负载 | 3% |
| 合计 | 14 物理核 / 20 逻辑核 |

## 3. 内存与插槽

| 项目 | 值 |
| --- | --- |
| 总物理内存 | 31.7 GB |
| 当前可用 | 7.9 GB |
| 已用比例 | 75.2% |

**内存条明细**

| 序号 | 插槽 | 容量 | 类型 | 标称频率 | 实际频率 | 厂商 | 型号/PN |
| --- | --- | --- | --- | --- | --- | --- | --- |
| DIMM1 | Controller0-ChannelA-DIMM0 | 16 GB | DDR5 | 4800 MHz | 4800 MHz | Samsung | M425R2GA3BB0-CQKOL |
| DIMM2 | Controller1-ChannelA-DIMM0 | 16 GB | DDR5 | 4800 MHz | 4800 MHz | Samsung | M425R2GA3BB0-CQKOL |

- **插槽使用**：已插 2 条 / 共 2 个插槽

## 4. 主板与 BIOS

| 项目 | 值 |
| --- | --- |
| 主板厂商 | LENOVO |
| 主板型号 | LNVNB161216 |
| 主板版本 | SDK0T76479 WIN |
| BIOS 厂商 | LENOVO |
| BIOS 版本 | QNCN36WW |
| BIOS 日期 | 2026-01-19 |
| 整机序列号 | BH022K3E |

## 5. 磁盘与分区

### 5.1 物理磁盘

| 编号 | 型号 | 介质 | 总线 | 容量 | 健康状态 | 固件 |
| --- | --- | --- | --- | --- | --- | --- |
| 0 | BG6 KIOXIA 1024GB | SSD | NVMe | 953.9 GB | Healthy | 11500105 |

### 5.2 分区使用情况

| 盘符 | 卷标 | 文件系统 | 总容量 | 剩余 | 使用率 | 健康 |
| --- | --- | --- | --- | --- | --- | --- |
| D: | 软件 | NTFS | 500 GB | 129.9 GB | 74% | Healthy |
| C: | - | NTFS | 453.6 GB | 258.1 GB | 43.1% | Healthy |

### 5.3 SSD / 磁盘可靠性（需管理员）

_无数据：该硬盘不支持可靠性计数器，或需要以管理员身份运行脚本_

## 6. 显卡与显示

| 显卡 | 显存(报告值) | 驱动版本 | 驱动日期 | 当前分辨率 | 刷新率 |
| --- | --- | --- | --- | --- | --- |
| GameViewer Virtual Display Adapter | - | 15.6.5.199 | 2026-02-28 | - | - |
| OrayIddDriver Device | - | 15.18.16.379 | 2026-11-11 | - | - |
| NVIDIA GeForce RTX 5060 Laptop GPU | 4 GB | 32.0.16.2114 | 2026-10-27 | 3840 x 2160 | 59 Hz |
| Intel(R) UHD Graphics | 2 GB | 32.0.101.7076 | 2025-11-04 | 1920 x 1200 | 165 Hz |

_说明：WMI 的 AdapterRAM 为 32 位字段，超过 4 GB 的显存会显示错误或截断，以下 nvidia-smi 数据更准确。_

**NVIDIA GPU（nvidia-smi 实测）**

| GPU | 显存总量 | 显存已用 | 驱动版本 |
| --- | --- | --- | --- |
| NVIDIA GeForce RTX 5060 Laptop GPU | 8151 MiB | 2210 MiB | 621.14 |

## 7. 网络

### 7.1 网卡

| 名称 | 描述 | 状态 | 速率 | MAC |
| --- | --- | --- | --- | --- |
| WLAN | Intel(R) Wi-Fi 6 AX203 | Up | 574 Mbps | A0-85-27-3A-42-DD |

### 7.2 IP 与 DNS

| 接口 | IPv4 | IPv6 | 默认网关 | DNS | 地址方式 |
| --- | --- | --- | --- | --- | --- |
| Intel(R) Wi-Fi 6 AX203 | 10.192.81.189 | fe80::8680:1a78:5269:da9c | 10.192.80.1 | 10.70.40.218, 202.96.209.133 | DHCP |

- **公网出口 IP**：188.253.12.43


## 8. 开发环境版本

| 工具 | 版本 |
| --- | --- |
| dotnet SDK | 9.0.320 |
| MSBuild | _未安装或不在 PATH_ |
| cl (MSVC) | _未安装或不在 PATH_ |
| gcc | gcc.exe (MinGW-W64 x86_64-msvcrt-posix-seh, built by Brecht Sanders) 13.1.0 |
| g++ | g++.exe (MinGW-W64 x86_64-msvcrt-posix-seh, built by Brecht Sanders) 13.1.0 |
| cmake | cmake version 4.1.1 |
| ninja | 1.11.1 |
| Qt qmake | QMake version 3.1 |
| python | Python 3.13.12 |
| python3 | python3.exe : Python was not found; run without arguments to install from the Microsoft Store, or disable this shortcut |
| pip | pip 25.3 from C:\Users\yang.xie\AppData\Local\Programs\Python\Python313\Lib\site-packages\pip (python 3.13) |
| node | v26.13.1 |
| npm | 11.20.0 |
| java | _未安装或不在 PATH_ |
| go | _未安装或不在 PATH_ |
| rustc | rustc 1.99.1 (58cf8f9c3 2026-10-13) |
| cargo | cargo 1.99.1 (5f94df478 2026-08-27) |
| git | git version 2.51.0.windows.1 |
| docker | _未安装或不在 PATH_ |
| nvcc (CUDA) | _未安装或不在 PATH_ |
| ssh | ssh.exe : OpenSSH_for_Windows_9.5p2, LibreSSL 3.8.2 |




