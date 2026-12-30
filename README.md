# BiostarLedControl Rust

BiostarLedControl Rust 是 Biostar 主板灯光客户端的原生 Rust 重写工程，面向 Windows 11 x64 和 BIOSTAR B650MP-E PRO（BIOS 5.41）。它提供命令行控制、桌面控制、灯效播放、旧配置兼容、系统托盘和登录后恢复，并保留旧版客户端的硬件行为与 lighting.json 格式。

工程移除了 .NET、WPF 和 WebView 运行依赖。硬件访问仍使用官方 PawnIO 运行时和 PawnIO.Modules 的签名 SMBus 模块。

## 界面预览

在左侧选择灯区，用色板、预设色或 HEX 值调色。下图中，RGB 接头 1 已应用淡紫色常亮灯效（`#AD91FF`）。

[![Rust 主窗口，左侧选择 RGB 接头 1，中间预览淡紫色灯条，右侧为 HSV 色板和 HEX 输入框](docs/images/lighting.png)](docs/images/lighting.png)

| I/O 灯区 · 彩虹循环 | 设置 · 双区后台播放 |
| :---: | :---: |
| [![五档速度下，I/O 灯区的预览灯条随彩虹循环变色，HEX 值同步更新](docs/images/rainbow.webp)](docs/images/rainbow.webp) | [![设置页显示 RGB 接头 1 正在播放极光，I/O 灯区正在播放彩虹循环](docs/images/background-effects.png)](docs/images/background-effects.png) |

以上画面录自 Rust 桌面端的模拟模式。点击图片可查看原图，也可以查看 [Rust 与 C# 界面对比](acceptance/p6-comparison-2026-12-30/README.md#ui-对比)。

## 项目状态

P0 到 P6 的代码和隔离验收已经执行。Rust 核心、CLI、桌面端、灯效、配置、播放、托盘、单实例、错误回滚、登录自启管理和便携包脚本已经完成。

P1 已完成管理员只读双区比对。P4 已完成管理员逐区写入、读回、恢复和退出码验收。P5 和 P6 的长测、配置互读、故障注入、UI 截图和性能对比使用内存模拟设备，并在报告中明确标注。

真实灯具人工目视确认、真实设备动态长测、人工托盘点击、注销登录、正式任务迁移和正式切换仍需要在目标环境中确认。模拟证据不会替代这些项目。

完整验收报告见 [P6 性能、UI、功能对比](acceptance/p6-comparison-2026-12-30/README.md)。实施计划见 [PLAN.md](PLAN.md)。

## 主要能力

### 硬件与控制器

- 读取主板、BIOS、Vivid LED DJ、PawnIO、BS_LED 服务和驱动文件状态
- 读取 RGB 接头 1（led-h1）和 I/O 灯区（led-io）
- 保留共享开关寄存器中的无关位
- 对整帧操作执行预读、修改、写入、读回确认和失败回滚
- 失败后停止播放，阻止盲目连续写入
- 相同灯光帧不产生重复寄存器写入
- 使用 SMBus 互斥锁和专用播放线程串行化硬件操作

### 灯效与桌面端

- 常亮、呼吸、慢闪、心跳、烛光、彩虹、极光和暮色
- 速度 1 到 5 档，两个灯区动态帧合并成一次事务
- 中文深色界面、两个灯区侧栏、HSV 色板、HEX 输入和六个预设色
- 应用、关灯、恢复、后台播放、托盘和单实例唤醒
- F5 读取灯区，Ctrl+Enter 应用灯效，色板方向键以 2.5% 步进调节
- AccessKit 辅助功能树
- DirectX 11 硬件渲染，必要时回退到 WARP

### 配置与登录自启

- 继续使用 %LOCALAPPDATA%/BiostarLedControl/lighting.json
- 兼容旧版灯区名称、枚举名称、大小写和数字字符串速度
- 单个损坏灯区不会阻止另一个有效灯区恢复
- 配置使用临时文件、刷盘和原子替换
- 登录自启通过 Windows Task Scheduler COM 管理
- 任务使用 --startup、10 秒登录延迟、当前用户和最高可用权限
- 同名陌生任务和路径变化时保留原任务，迁移需要第二次确认

## 工程结构

~~~text
BiostarLedControl-rust/
├── crates/led-core       颜色、灯区、寄存器事务和灯效纯函数
├── crates/led-runtime    播放队列、时钟、配置和设备抽象
├── crates/led-win        PawnIO、Windows 诊断、托盘和任务计划
├── apps/cli              BiostarLedControl.exe
├── apps/desktop          BiostarLedControl.Desktop.exe
├── assets                应用图标
├── testdata              版本化灯效参考数据
├── acceptance            P1、P4 和 P6 验收记录
├── scripts               检查、QA、打包和恢复脚本
├── Cargo.toml
├── Cargo.lock
├── PLAN.md
└── README.md
~~~

核心灯效、配置和寄存器事务不依赖真实硬件，可以在普通权限和离线环境下测试。Windows API 和 PawnIO 的不安全代码集中在平台封装中。

## 系统要求

开发环境需要 Windows 11 x64、Rust stable、x86_64-pc-windows-msvc target、Visual Studio MSVC、Windows SDK 和 PowerShell 7。当前验证工具链为 rustc 1.101.0。

运行控制器需要 Windows 11 x64、BIOSTAR B650MP-E PRO、BIOS 5.41、官方 PawnIO、管理员权限，并且必须退出 Vivid LED DJ 和其它 SMBus 灯光控制程序。

## 构建

~~~powershell
$env:Path = "$env:USERPROFILE/.cargo/bin;$env:Path"
cargo build --workspace --release --locked --target x86_64-pc-windows-msvc
~~~

CLI 文件名是 BiostarLedControl.exe。桌面端在 Cargo 目录中的内部文件名是 biostar-led-control-desktop.exe，发布脚本会将它命名为 BiostarLedControl.Desktop.exe。

隔离模拟构建不会加载 PawnIO，也不会访问正式配置或 SMBus。

~~~powershell
$env:CARGO_TARGET_DIR = "$(Get-Location)/target-simulation"
cargo build -p biostar-led-control-desktop --features simulation-only --release --locked --offline --target x86_64-pc-windows-msvc
~~~

模拟配置可以通过 BIOSTAR_LED_PROTOTYPE_CONFIG 指向独立的绝对路径。QA 脚本会设置 BIOSTAR_LED_QA_MODE=benchmark 并使用隔离目录。

## CLI 使用

### 帮助和诊断

~~~powershell
.\BiostarLedControl.exe --help
.\BiostarLedControl.exe probe
~~~

probe 只读取主板、注册表、进程、驱动文件和服务状态，不加载 PawnIO，也不访问灯控寄存器。

### 读取控制器

~~~powershell
.\BiostarLedControl.exe probe --controller
.\BiostarLedControl.exe probe --controller --zone led-h1
.\BiostarLedControl.exe probe --controller --zone led-io
~~~

### 应用常亮颜色和关灯

~~~powershell
.\BiostarLedControl.exe set --zone led-h1 --color FF8000
.\BiostarLedControl.exe set --color 00FF80 --zone led-io
.\BiostarLedControl.exe off --zone led-io
~~~

灯区 ID 不区分大小写。颜色必须是六位十六进制值，不接受带井号的形式。set 和 off 只修改指定灯区，并在写入后读回确认。

| 退出码 | 含义 |
| ---: | --- |
| 0 | 命令成功 |
| 2 | 参数或命令格式错误 |
| 3 | 权限、硬件、驱动、兼容性或读回确认失败 |

CLI 不读取或修改桌面配置，也不会启动桌面窗口。

## 桌面端使用

~~~powershell
.\BiostarLedControl.Desktop.exe
.\BiostarLedControl.Desktop.exe --zone led-h1
.\BiostarLedControl.Desktop.exe --startup
~~~

普通启动打开主窗口并读取灯区。--zone 指定初始灯区。--startup 只建立托盘并恢复已保存的两个灯区，不主动打开窗口。

点击应用灯效后才会写入硬件。编辑颜色、选择灯效和预览只修改当前草稿。关闭窗口会保留草稿、托盘和后台播放。右键托盘图标可以打开窗口或退出程序。

## 配置格式

文件位置为 %LOCALAPPDATA%/BiostarLedControl/lighting.json。

~~~json
{
  "led-h1": {
    "enabled": true,
    "effect": "Breathe",
    "color": "FF0000",
    "speed": 3
  },
  "led-io": {
    "enabled": false,
    "effect": "Sunset",
    "color": "AD91FF",
    "speed": 5
  }
}
~~~

enabled 表示灯区是否开启。effect 使用旧版枚举名。color 使用六位大写 RGB。speed 范围为 1 到 5。未知灯区会被忽略。损坏条目会产生警告，完整损坏文件会保留原文件并阻止覆盖保存。

## 硬件模块和安全边界

官方 PawnIO.Modules 0.2.12 的 SmbusPIIX4.bin 必须由用户单独安装或放入发布包。模块来源是 [PawnIO.Modules 0.2.12](https://github.com/namazso/PawnIO.Modules/releases/tag/0.2.12)，SHA-256 为 91F9B4B1C39E3D399CE48477A89D8F6BD3E58A2241064A4DAEC3A1513DFF56E5。

仓库默认不包含该二进制。正式发布包会核对模块哈希，并在 licenses/PawnIO.Modules-COPYING.txt 提供许可文本。PawnIO 驱动和 PawnIOLib.dll 由官方 PawnIO 安装提供，不由本工程复制或替换。

硬件访问必须满足目标主板和 BIOS 匹配、Vivid LED DJ 未运行、具备管理员权限、PawnIO 库和模块通过路径及 SHA-256 核对。所有 SMBus 读写在同一把互斥锁和播放线程内完成。写入失败或读回不一致时停止播放并尝试恢复寄存器快照。

## 测试与验收

快速离线检查：

~~~powershell
.\scripts\check.ps1
~~~

脚本依次运行格式检查、workspace Clippy、workspace 测试和 Release 构建。默认测试不访问真实 SMBus、灯控寄存器、正式配置或登录任务。

单独运行检查：

~~~powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --locked --offline
cargo build --workspace --release --locked --offline --target x86_64-pc-windows-msvc
~~~

测试覆盖 4,000 帧灯效参考数据、寄存器顺序与回滚、CLI 退出码、兼容性判断、旧配置读写、播放并发、慢设备、单实例、窗口重建、HEX/HSV、键盘快捷键和任务 XML 只读校验。

桌面性能和 UI 脚本位于 scripts/qa。

~~~powershell
.\scripts\qa\build-reference.ps1
.\scripts\qa\screens.ps1
.\scripts\qa\measure-desktop.ps1
.\scripts\verify-p4.ps1
~~~

P1 记录位于 [acceptance/p1-readonly-2026-12-29](acceptance/p1-readonly-2026-12-29/README.md)。P4 记录位于 [acceptance/p4-write-2026-12-29](acceptance/p4-write-2026-12-29/README.md)。P6 对比位于 [acceptance/p6-comparison-2026-12-30](acceptance/p6-comparison-2026-12-30/README.md)。

## 性能摘要

两个版本使用同一台 Windows 11 x64 机器、同一套内存寄存器和隔离配置。每个场景预热 12 秒，采样 30 秒。

| 场景 | C# 工作集 | Rust 工作集 | C# 私有工作集 | Rust 私有工作集 |
| --- | ---: | ---: | ---: | ---: |
| 静态托盘 | 72.18 MiB | 13.92 MiB | 11.87 MiB | 1.54 MiB |
| 静态窗口 | 148.21 MiB | 50.65 MiB | 47.83 MiB | 22.78 MiB |
| 关闭窗口 | 149.46 MiB | 26.72 MiB | 47.82 MiB | 3.86 MiB |
| 动态托盘 | 74.82 MiB | 13.92 MiB | 13.36 MiB | 1.52 MiB |
| 动态窗口 | 152.88 MiB | 52.82 MiB | 47.49 MiB | 24.83 MiB |

Rust 的 30 分钟内存模拟长测完成 9,378 次双区事务，最大并发为 1，慢事务后最短间隔 366 ms，退出时没有在途事务。完整数据和限制见 P6 报告。

## 便携包

~~~powershell
.\scripts\package.ps1
~~~

脚本会在 outputs/BiostarLedControl-rust-win-x64 生成目录和 ZIP，并保护已经存在的同名输出。打包过程会检查入口文件、PawnIO 模块哈希、桌面管理员和 DPI 清单、CLI 权限清单、PE 依赖、许可证文件和载荷 SHA256SUMS。

发布包不包含正式用户配置，不会覆盖旧版发布目录。当前发布包和 ZIP 的哈希、文件数和验收记录见 P6 报告。

## 迁移、回退和恢复

Rust 包应与旧版保持在不同目录。正式切换前备份 lighting.json、旧版登录任务 XML、启用状态、动作路径、参数和两个灯区的读回状态。

出现读回不一致、配置无法兼容、重复控制进程、登录任务异常或无法确认恢复状态时，应先退出 Rust 并保留故障现场。恢复配置文件和任务定义不会自动恢复硬件灯效，必须重新读取两个灯区并单独核对灯具状态。

如果会话异常中断，可以先阅读 [CONTINUATION.md](CONTINUATION.md)，再执行 scripts/continue-check.ps1。该检查点是人工恢复工具，不是系统后台保活任务。

## 许可证和第三方依赖

Rust 依赖版本固定在 Cargo.lock。发布包的 licenses 目录包含 PawnIO 模块许可、Rust 依赖声明以及 egui 默认字体所需的字体许可文本。发布包没有复制 Windows 系统中文字体，桌面端只读映射本机字体文件。

使用或重新分发 PawnIO 模块前，应同时遵守官方 PawnIO 和 PawnIO.Modules 的许可条件。

## 开发约定

1. 保持 Rust 工程与相邻旧 C# 仓库分离。
2. 新测试默认使用内存设备和临时配置。
3. 默认测试、构建和打包脚本不访问正式硬件、正式配置或正式登录任务。
4. 修改寄存器事务时补充写入顺序、保留位和回滚测试。
5. 修改 UI 时重新生成主窗口、最小窗口和设置页截图。
6. 真机操作保留读回和恢复证据，并区分设备读回与灯具目视观察。
7. 提交前运行 scripts/check.ps1 和 git diff --check。

## 仓库

GitHub 仓库地址为 [YannFang2002/BiostarLedControl-rust](https://github.com/YannFang2002/BiostarLedControl-rust)。默认分支为 master。
