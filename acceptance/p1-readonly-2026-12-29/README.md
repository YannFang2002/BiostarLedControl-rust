# P1 管理员真机只读验收

验收时间：2026-12-29 22:12（UTC+8）。

## 结论

管理员权限下，Rust Release CLI 与正在使用的旧版发布目录各读取两轮，两个灯区的启用状态、模式和 RGB 全部一致，两轮之间没有变化：

| 灯区 | 启用 | 模式 | 颜色 | 常亮判定 |
| --- | --- | --- | --- | --- |
| `led-h1` | 关闭 | `0x81` | `#AD91FF` | 是 |
| `led-io` | 关闭 | `0x89` | `#4B1473` | 是 |

主板为 `BIOSTAR Group B650MP-E PRO`，BIOS `5.41`，Vivid LED DJ 未运行。两次 Rust `probe --controller` 均返回 `0`。

## 对象和完整性

- Rust 可执行文件 SHA-256：`6FBB79191825F63F70F9300940A7DC17DB2CC7282DED2066FCB82C6CCF4D6976`。
- Rust 与旧版使用的 `SmbusPIIX4.bin` SHA-256 均为 `91F9B4B1C39E3D399CE48477A89D8F6BD3E58A2241064A4DAEC3A1513DFF56E5`。
- 旧版运行目录的 `BiostarLedControl.Core.dll` SHA-256：`24388F937B6A204F3F8D11CF8D53C881AEEF0302A5B98AF0BD6BBA692F26ED73`。
- 旧版进程 PID `18124`、启动时间和可执行文件路径在验收前后相同，进程保持运行。
- 正式 `lighting.json` 验收前后 SHA-256 均为 `FF6684A86F7F44EF86703EEC2049D0D28570CFBED0F8196DA75044AB7E6E9E20`。
- 原 C# 源码、旧版仓库、正式登录任务和正式配置均未修改。

## 零写调用边界

旧版侧直接加载运行目录的 Core DLL，只构造 `LedController` 并调用实例方法 `Read(LedZone)`。验收代码没有调用 `SetColor`、`TurnOff`、`Apply` 或私有 `WriteRegister`。Rust 侧只调用没有写入命令的 `BiostarLedControl.exe probe --controller`。因此验收工具发出的灯控写调用为 0。

该结论是受控 API 调用边界和代码路径的证据，没有使用独立的 SMBus 报文探针或驱动级写计数器复核物理总线。

## 原始证据

`SHA256SUMS` 覆盖本目录中的两份 Rust 输出、旧版两轮读取 JSON 和汇总结论。原始管理员脚本保存在被 Git 忽略的本机 `artifacts/p1-acceptance/run-readonly.ps1`，其 SHA-256 为 `45c722658d44ebe1cf289fb81795e48c1caf688cae0c33e4360b89de33d8c30b`。
