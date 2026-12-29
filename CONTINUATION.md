# 异常中断恢复检查点

本文件用于会话异常退出后的人工接续。它不是 Windows 计划任务，也不会在后台自行启动进程。当前环境禁止本会话创建自动化保活任务，因此没有声明已经注册系统保活。

## 当前目标

继续完成 Rust 客户端的独立构建、性能/UI/功能对比、便携包、验收报告和最终状态核对。旧 C# 仓库 ../BiostarLedControl 与正式进程、登录任务和正式配置必须保持不变。

## 接续顺序

在工程根目录执行：

PowerShell 命令：
$env:Path = $env:USERPROFILE + '\\.cargo\\bin;' + $env:Path
Get-Content CONTINUATION.md
Get-Content acceptance/p6-comparison-2026-12-30/README.md -ErrorAction SilentlyContinue
cargo fmt --all -- --check
cargo test --workspace --locked --offline

1. 先检查 git status --short --branch 和 Get-Process BiostarLedControl*。
2. 继续运行 scripts/qa/measure-desktop.ps1。它只使用 artifacts/qa 下的隔离 WPF/Rust 测试程序和临时配置。
3. 运行 scripts/package.ps1 生成 ../../outputs/BiostarLedControl-rust-win-x64。脚本会保护已有目录，不覆盖旧包。
4. 运行 scripts/verify-p4.ps1，然后运行最终检查脚本。
5. 完成 acceptance/p6-comparison-2026-12-30/README.md，其中必须区分实机证据、模拟证据和未测项目。

## 已完成证据

- acceptance/p1-readonly-2026-12-29/
- acceptance/p4-write-2026-12-29/
- artifacts/soak-1800.json 及其 P6 复制件
- artifacts/runtime-repeats.json
- artifacts/qa/ 下的截图和隔离参考程序

不要删除、覆盖或移动旧包、正式配置、正式登录任务或旧客户端。
