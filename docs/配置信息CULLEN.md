# 本机配置信息（Windows）

> 采集时间：2026-12-28 15:05:30 ｜ 计算机：CULLEN ｜ 输出文件：`配置信息.md`

## 1. 系统概况

| 项目 | 值 |
| --- | --- |
| 主机名 | CULLEN |
| 操作系统 | Microsoft Windows 10 专业版 |
| 版本号 | 10.0.19044 (Build 19044) |
| 系统架构 | 64 位 |
| 安装日期 | 2022-09-22 |
| 上次启动 | 2026-11-18 |
| 已运行 | 39 天 22 小时 40 分钟 |
| 当前用户 | CULLEN\cullen |
| 登录名 | cullen |
| 计算机型号 | Dell Inc. Inspiron 3670 |
| 系统类型 | x64-based PC |
| 工作组/域 | oxitechnology.com |
| 时区 | (UTC+08:00) Beijing, Chongqing, Hong Kong, Urumqi |
| 系统目录 | C:\Windows |
| PowerShell | 5.1.19041.1320 |

## 2. CPU

| 项目 | 值 |
| --- | --- |
| 型号 | Intel(R) Core(TM) i5-9400 CPU @ 2.90GHz |
| 插槽 | U3E1 |
| 物理核数 | 6 |
| 逻辑核数 | 6 |
| 基础频率 | 2904 MHz |
| L2 缓存 | 2 MB |
| L3 缓存 | 9 MB |
| 虚拟化固件启用 | 否 |
| 当前负载 | 6% |
| 合计 | 6 物理核 / 6 逻辑核 |

## 3. 内存与插槽

| 项目 | 值 |
| --- | --- |
| 总物理内存 | 15.8 GB |
| 当前可用 | 8.6 GB |
| 已用比例 | 45.3% |

**内存条明细**

| 序号 | 插槽 | 容量 | 类型 | 标称频率 | 实际频率 | 厂商 | 型号/PN |
| --- | --- | --- | --- | --- | --- | --- | --- |
| DIMM1 | DIMM1 | 8 GB | DDR4 | 2400 MHz | 2400 MHz | 80AD000080AD | HMA81GU6AFR8N-UH |
| DIMM2 | DIMM2 | 8 GB | DDR4 | 2666 MHz | 2400 MHz | 80AD000080AD | HMA81GU6JJR8N-VK |

- **插槽使用**：已插 2 条 / 共 2 个插槽

## 4. 主板与 BIOS

| 项目 | 值 |
| --- | --- |
| 主板厂商 | Dell Inc. |
| 主板型号 | 0R6JMP |
| 主板版本 | A00 |
| BIOS 厂商 | Dell Inc. |
| BIOS 版本 | 2.33.0 |
| BIOS 日期 | 2023-08-31 |
| 整机序列号 | CC7PG13 |

## 5. 磁盘与分区

### 5.1 物理磁盘

| 编号 | 型号 | 介质 | 总线 | 容量 | 健康状态 | 固件 |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | KBG40ZNS256G NVMe KIOXIA 256GB | SSD | NVMe | 238.5 GB | Healthy | 10410104 |
| 0 | ST2000DM008-2FR102 | HDD | SATA | 1.8 TB | Healthy | 0001 |

### 5.2 分区使用情况

| 盘符 | 卷标 | 文件系统 | 总容量 | 剩余 | 使用率 | 健康 |
| --- | --- | --- | --- | --- | --- | --- |
| D: | 系统 | NTFS | 932 GB | 506.1 GB | 45.7% | Healthy |
| E: | 文档 | NTFS | 931 GB | 857.5 GB | 7.9% | Healthy |
| C: | 系统 | NTFS | 237.4 GB | 44.6 GB | 81.2% | Healthy |

### 5.3 SSD / 磁盘可靠性（需管理员）

| 编号 | 通电时长 | 通电次数 | 温度 | 磨损 | 读错误总计 |
| --- | --- | --- | --- | --- | --- |
| 1 | 小时 | 次 | 35 | 0% | - |
| 0 | 32788 小时 | 次 | 40 | 0% | 0 |

## 6. 显卡与显示

| 显卡 | 显存(报告值) | 驱动版本 | 驱动日期 | 当前分辨率 | 刷新率 |
| --- | --- | --- | --- | --- | --- |
| GameViewer Virtual Display Adapter | - | 15.6.5.199 | 2026-02-28 | - | - |
| Intel(R) UHD Graphics 630 | 1 GB | 27.20.100.9664 | 2021-06-01 | - | - |
| NVIDIA GeForce GT 730 | 2 GB | 30.0.14.7464 | 2023-10-10 | 1920 x 1080 | 60 Hz |

_说明：WMI 的 AdapterRAM 为 32 位字段，超过 4 GB 的显存会显示错误或截断，以下 nvidia-smi 数据更准确。_

**NVIDIA GPU（nvidia-smi 实测）**

| GPU | 显存总量 | 显存已用 | 驱动版本 |
| --- | --- | --- | --- |
| NVIDIA GeForce GT 730 | 2048 MiB | 394 MiB | 474.64 |

## 7. 网络

### 7.1 网卡

| 名称 | 描述 | 状态 | 速率 | MAC |
| --- | --- | --- | --- | --- |
| 以太网 | Realtek PCIe GBE Family Controller | Up | 1 Gbps | E4-54-E8-CD-6D-50 |
| vEthernet (Default Switch) | Hyper-V Virtual Ethernet Adapter | Up | 10 Gbps | 00-15-5D-67-8A-3D |

### 7.2 IP 与 DNS

| 接口 | IPv4 | IPv6 | 默认网关 | DNS | 地址方式 |
| --- | --- | --- | --- | --- | --- |
| Realtek PCIe GBE Family Controller | 10.20.30.20 | fe80::e9eb:4dfc:7029:4c82 | 10.20.30.1 | 10.20.10.15, 202.96.209.133 | DHCP |
| Hyper-V Virtual Ethernet Adapter | 172.17.144.1 | fe80::702c:4aed:cce:4a23 | - | - | 静态 |

- **公网出口 IP**：未检测（无外网或查询失败）



## 8. 开发环境版本

| 工具 | 版本 |
| --- | --- |
| dotnet SDK | 5.0.416 |
| MSBuild | Microsoft(R) 生成引擎版本 4.8.4084.0 |
| cl (MSVC) | cl.exe : 用于 x64 的 Microsoft (R) C/C++ 优化编译器 19.29.30154 版 |
| gcc | _未安装或不在 PATH_ |
| g++ | _未安装或不在 PATH_ |
| cmake | cmake version 3.25.0-rc1 |
| ninja | 1.8.2 |
| Qt qmake | _未安装或不在 PATH_ |
| python | python.exe : Python was not found but can be installed from the Microsoft Store: ms-windows-store://pdp/?productid=9NJ4 |
| python3 | python3.exe : Python was not found but can be installed from the Microsoft Store: ms-windows-store://pdp/?productid=9NJ |
| pip | _未安装或不在 PATH_ |
| node | v18.12.1 |
| npm | 8.19.2 |
| java | java.exe : java version "17.0.1" 2021-10-19 LTS |
| go | _未安装或不在 PATH_ |
| rustc | _未安装或不在 PATH_ |
| cargo | _未安装或不在 PATH_ |
| git | git version 2.33.0.windows.2 |
| docker | _未安装或不在 PATH_ |
| nvcc (CUDA) | _未安装或不在 PATH_ |
| ssh | _未安装或不在 PATH_ |


