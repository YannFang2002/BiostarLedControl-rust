# BiostarLedControl Rust 重写工程

本目录是面向 BIOSTAR B650MP-E PRO、BIOS 5.41 的 Rust 重写工程。完整范围、阶段和验收标准见 [PLAN.md](PLAN.md)。当前完成 P0 工程基线、P1 只读 CLI 及管理员真机验收、P2 模拟桌面原型、P3 灯控核心、P4 双区可写 CLI 与管理员真机读回验收，以及 P5 播放与配置核心。P6–P8 和桌面端真机联调仍在进行。

## 当前命令

```text
BiostarLedControl
  probe                           显示主板、驱动和灯区状态
  probe --controller              读取两个灯区的控制器状态
  probe --controller --zone <id>   读取单个灯区的控制器状态
  set --zone <id> --color <RRGGBB> 将单个灯区设为常亮颜色
  off --zone <id>                  关闭单个灯区
```

`probe` 只读取注册表、进程、驱动文件和驱动服务状态，不加载 PawnIO。`probe --controller` 会核对主板、BIOS、Vivid 进程、PawnIO 库、模块哈希和管理员权限，再通过 PawnIO 读取控制器。写入命令使用相同的设备检查。

参数错误返回 `2`，硬件、权限或兼容检查失败返回 `3`。

## P2 桌面原型

```powershell
cargo run -p biostar-led-control-desktop
cargo run -p biostar-led-control-desktop -- --startup
```

桌面原型使用直接 `egui + winit + egui-wgpu`，没有隐藏的 eframe 主窗口。主线程只负责托盘和窗口事件，灯光播放继续由 `led-runtime` 的专用线程持有模拟设备。主窗口打开时才创建渲染设备、交换链、字体纹理和窗口对象；关闭窗口会丢弃整个 `WindowView`，托盘、草稿、模拟配置和后台播放保留。托盘左键和“打开灯控”菜单重建窗口，右键菜单提供退出。托盘和全局事件处理器在进程内只创建或设置一次。

原型另用当前用户命名的事件和互斥对象实现单实例。名称属于独立的 Rust 原型作用域，不会压制仍运行的旧 C# 客户端。已有实例收到普通重复启动时显示并激活已有窗口；重复的 `--startup` 静默退出。命名对象和监听线程只有一个所有者，退出时等待监听线程结束。

界面包含两灯区侧栏、八种灯效、五档速度、动态灯条预览、HSV 色板、HEX 输入、六个原有预设色、恢复/关灯/应用操作和设置页。预览由可见窗口每 33 ms 驱动，静态灯效、最小化、遮挡和关闭窗口时停止。编辑和预览只改桌面草稿，模拟设备在点击应用或关灯后才变化。`Ctrl+Enter` 应用，`F5` 读取；HEX 输入框、下拉框和滑块使用 egui 的键盘焦点与辅助功能树。

中文使用本机 `Microsoft YaHei` 系统字体，缺少该字体时回退到 egui 默认字体，不会把 Windows 字体文件收入仓库。模拟配置固定写到 `%LOCALAPPDATA%\BiostarLedControl\prototype\lighting.json`；测试或隔离运行可用 `BIOSTAR_LED_PROTOTYPE_CONFIG` 指向临时文件。原型不带管理员清单，不加载 PawnIO，也不读写正式 `lighting.json`。

本机 125% DPI 的 Release 实测中，窗口打开约占用 389 MB 工作集、540 MB 私有内存，关闭后延迟回收并稳定在约 120 MB 工作集、204 MB 私有内存；只有托盘的 `--startup` 约 16 MB 工作集、2.8 MB 私有内存。窗口句柄归零，工作集和私有内存分别下降约 69% 和 62%，GPU 后端线程和驱动分配仍驻留。这个峰值明显高于传统原生控件，P6 真机联调前要继续检查多显示器缩放和长时间重建；当前保留 wgpu，因为销毁后确实释放窗口、交换链和绘制状态，中文、预览和重建边界均满足原型。

## 构建与离线检查

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
cargo build --workspace --release --locked --target x86_64-pc-windows-msvc
.\scripts\check.ps1
```

`scripts\check.ps1` 依次运行格式检查、Clippy、工作区测试和 Release 构建。默认测试只使用内存里的寄存器替身，不访问 SMBus、灯控寄存器、用户配置或登录任务。

当前测试覆盖 4,000 帧灯效参考数据、寄存器写入顺序与故障回滚、CLI 参数和退出码、兼容性判断、PawnIO 返回结果校验，以及串行播放、双区帧合并、慢设备和失败路径、旧配置读写及退出等待。桌面测试覆盖草稿隔离、HEX/HSV、预设色、33 ms 预览、键盘快捷键和托盘/窗口所有权。播放、配置和桌面测试只使用模拟设备、临时目录或无窗口 egui。

单实例默认测试使用带进程号和递增编号的临时事件/互斥对象，覆盖重复启动唤醒、启动模式静默、监听只能注册一次以及所有者退出后重新创建。本机真实进程验证还覆盖了：首个 `--startup` 不创建窗口；重复启动返回 `0` 且不替换托盘所有者；普通重复启动让首个进程创建窗口；关闭窗口后第三次启动再次创建窗口。

## 控制器读写准备

控制器读写需要 Windows x64、已安装的 PawnIO 2.2.0、管理员权限，以及放在 CLI 可执行文件同目录的官方签名模块 `SmbusPIIX4.bin`。模块来自 [PawnIO.Modules 0.2.12](https://github.com/namazso/PawnIO.Modules/releases/tag/0.2.12)，SHA-256 为 `91F9B4B1C39E3D399CE48477A89D8F6BD3E58A2241064A4DAEC3A1513DFF56E5`。仓库和默认构建不包含该二进制。

本机旧版保存的核验副本位于 `..\BiostarLedControl\artifacts\PawnIO\SmbusPIIX4.bin`，可复制到目标运行目录。真机读取前先退出 Vivid LED DJ 和其他 SMBus 播放源。

```powershell
.\BiostarLedControl.exe probe --controller
.\BiostarLedControl.exe set --zone led-h1 --color FF8000
.\BiostarLedControl.exe off --zone led-io
```

`set` 把所选灯区设为指定颜色的常亮模式，`off` 只清除所选灯区的启用位。两者均在同一把 SMBus 互斥锁和同一个 PawnIO 会话中完成预读、写入、写后读回和失败恢复，不读写用户的 `lighting.json`。`set` 的两个选项可以互换顺序，灯区 ID 忽略大小写，颜色必须是六位十六进制。

## 当前验证状态

P0 工程初始化、离线测试、格式检查、Clippy 和 Release 构建已完成。普通权限下的 `probe`、帮助、参数错误和管理员权限错误路径可以验证。P1 已在目标主板上以管理员权限完成两轮双区只读比对：Rust 与旧版发布 DLL 的状态、模式和颜色一致，旧版进程、登录任务和正式配置未变。逐区读值、SHA-256 清单和零写调用边界见 [P1 验收记录](acceptance/p1-readonly-2026-12-29/README.md)。P2 完成模拟实现和本机窗口实测，仍待人工用鼠标逐一确认托盘左键、右键菜单、遮挡恢复和不同 DPI 下的键盘焦点。[P4 管理员真机记录](acceptance/p4-write-2026-12-29/README.md)包含 10 步写入及 13 次双区读回，两个灯区均已恢复原色、原模式和关闭状态。可用 scripts/verify-p4.ps1 离线复核。实际发光效果尚未目视确认。

## 当前交付状态（2026-12-30）

Rust 客户端核心、CLI、桌面窗口、原生 DirectX 11 渲染、托盘、单实例、旧配置兼容、COM 登录自启读写、错误回滚和便携包已完成。性能、UI 和功能对比记录位于 acceptance/p6-comparison-2026-12-30/README.md。便携包位于 ../../outputs/BiostarLedControl-rust-win-x64/，没有替换旧版正式目录。

最新构建在隔离内存设备上验证了静态零周期写入、双区播放串行化、20 次窗口开关、配置互读、损坏配置隔离和写入失败后的重新读取。P1/P4 的管理员真机证据保持在原目录。真实灯具目视观察、真实设备动态长测、人工托盘点击、真实登录注销和正式任务迁移仍是待用户确认的项目，不能用模拟结果代替。

本会话环境禁止创建自动化保活任务。仓库提供 CONTINUATION.md 和 scripts/continue-check.ps1 作为异常中断后的人工恢复检查点，不表示已经注册后台保活。
