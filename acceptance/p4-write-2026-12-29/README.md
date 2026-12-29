# P4 双区写入与恢复验收

2026-12-29 22:48（UTC+8），在 BIOSTAR Group B650MP-E PRO、BIOS 5.41 上以管理员身份运行 x64 Release CLI。代码版本为 dc3c8fd，验收时仓库为 0f439d5。Vivid LED DJ 未运行。

**控制器验收通过。** 两次初始读数一致。下表每一步先运行单区命令，再启动独立 CLI 进程读回两区。10 条命令均返回 0，确认行与随后读数一致。每次非目标区的开关、RGB 和模式均保持原值。第 5 步、第 10 步及[最终一次完整读回](final-probe.txt)与[原始基线](baseline-probe-1.txt)逐字节一致。

| 步骤 | 操作 | H1 模式 0x81 | I/O 模式 0x89 |
| --- | --- | --- | --- |
| 0 | [再次确认基线](baseline-probe-2.txt) | 关 AD91FF | 关 4B1473 |
| 1 | [H1 红](01-h1-set-red-probe.txt) | 开 FF0000 | 关 4B1473 |
| 2 | [H1 绿，交换参数顺序](02-h1-set-green-swapped-order-probe.txt) | 开 00FF00 | 关 4B1473 |
| 3 | [H1 关闭，大写 ID](03-h1-off-uppercase-zone-probe.txt) | 关 00FF00 | 关 4B1473 |
| 4 | [H1 恢复原色](04-h1-restore-color-probe.txt) | 开 AD91FF | 关 4B1473 |
| 5 | [H1 恢复关闭](05-h1-restore-off-probe.txt) | 关 AD91FF | 关 4B1473 |
| 6 | [I/O 红，大写 ID](06-io-set-red-uppercase-zone-probe.txt) | 关 AD91FF | 开 FF0000 |
| 7 | [I/O 绿，交换参数顺序](07-io-set-green-swapped-order-probe.txt) | 关 AD91FF | 开 00FF00 |
| 8 | [I/O 关闭](08-io-off-probe.txt) | 关 AD91FF | 关 00FF00 |
| 9 | [I/O 恢复原色](09-io-restore-color-probe.txt) | 关 AD91FF | 开 4B1473 |
| 10 | [I/O 恢复关闭](10-io-restore-off-probe.txt) | 关 AD91FF | 关 4B1473 |

## 验收范围

- 帮助返回 0，非法颜色和未知灯区均返回 2。独立的普通权限检查中，有效写命令在打开 PawnIO 会话前被拒绝并返回 3。
- 旧版进程 18124 保持运行，启动时间和路径未变。登录任务名称、状态、路径及参数未变，仍使用旧程序和 --startup。正式配置前后 SHA-256 均为 FF6684A86F7F44EF86703EEC2049D0D28570CFBED0F8196DA75044AB7E6E9E20。
- [汇总](summary.json) 中 recovery 只记录异常恢复分支，正常流程已在第 4、5、9、10 步完成恢复，无需启动异常分支。10 是命令数，单条命令可能涉及多次寄存器操作。
- 未直接观察灯具发光、未测断电保持。CLI 显示完整模式字节和两个启用位，未显示共享开关 0x97 的其他位。保留位变化与故障回滚另由模拟寄存器测试覆盖。真机没有注入故障。

## 离线复核

在仓库根目录执行 `pwsh -NoProfile -File ./scripts/verify-p4.ps1`。脚本只读取归档，检查 [29 份文件的 SHA-256](SHA256SUMS)、命令参数、退出码、各步双区状态和运行环境。验收脚本 SHA-256 为 C198077553542344142733FE594385D89338D1E7DFB6B7454ACF578CFF66C3DD，CLI 为 9496A0530CBA8E628448B3116FD40034D6EB4CA8B32CC32813B12BF544FD4032。签名模块与旧版及 P1 一致。

本机原始记录保留在被忽略的 artifacts/p4-acceptance/run/，原 28 项哈希已复核。归档对汇总中的任务名做了 SID 脱敏，并补入独立的普通权限记录。原汇总 SHA-256 为 5b0bbd31407252e1615aeb283a11f9914e3985d9753e7b4d183fbaf12830e6c6。
