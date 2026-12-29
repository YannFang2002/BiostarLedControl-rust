# BiostarLedControl Rust 重写工程

本目录是面向 BIOSTAR B650MP-E PRO、BIOS 5.41 的 Rust 重写工程。完整范围、阶段和验收标准见 [PLAN.md](PLAN.md)。当前完成 P0 工程基线、P1 只读 CLI 离线实现、P3 灯控核心和 P5 播放与配置核心。P1 管理员真机只读验收、P2/P4/P6–P8 以及真实设备联调尚未完成。

## 当前命令

```text
BiostarLedControl
  probe                           显示主板、驱动和灯区状态
  probe --controller              读取两个灯区的控制器状态
  probe --controller --zone <id>   读取单个灯区的控制器状态
```

`probe` 只读取注册表、进程、驱动文件和驱动服务状态，不加载 PawnIO。`probe --controller` 会核对主板、BIOS、Vivid 进程、PawnIO 库、模块哈希和管理员权限，再通过 PawnIO 读取控制器。当前只提供只读命令，尚未实现 `set` 和 `off`。

参数错误返回 `2`，硬件、权限或兼容检查失败返回 `3`。

## 构建与离线检查

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
cargo build --workspace --release --locked --target x86_64-pc-windows-msvc
.\scripts\check.ps1
```

`scripts\check.ps1` 依次运行格式检查、Clippy、工作区测试和 Release 构建。默认测试只使用内存里的寄存器替身，不访问 SMBus、灯控寄存器、用户配置或登录任务。

当前测试覆盖 4,000 帧灯效参考数据、寄存器写入顺序与故障回滚、CLI 参数和退出码、兼容性判断、PawnIO 返回结果校验，以及串行播放、双区帧合并、慢设备和失败路径、旧配置读写及退出等待。播放与配置测试只使用模拟设备和临时目录。

## 控制器只读读取准备

控制器读取需要 Windows x64、已安装的 PawnIO 2.2.0、管理员权限，以及放在 CLI 可执行文件同目录的官方签名模块 `SmbusPIIX4.bin`。模块来自 [PawnIO.Modules 0.2.12](https://github.com/namazso/PawnIO.Modules/releases/tag/0.2.12)，SHA-256 为 `91F9B4B1C39E3D399CE48477A89D8F6BD3E58A2241064A4DAEC3A1513DFF56E5`。仓库和默认构建不包含该二进制。

本机旧版保存的核验副本位于 `..\BiostarLedControl\artifacts\PawnIO\SmbusPIIX4.bin`，可复制到目标运行目录。真机读取前先退出 Vivid LED DJ 和其他 SMBus 播放源。

## 当前验证状态

P0 工程初始化、离线测试、格式检查、Clippy 和 Release 构建已完成。普通权限下的 `probe`、帮助、参数错误和管理员权限错误路径可以验证。目标主板上的管理员只读双区比对尚未执行，因此尚未进入可写 CLI 和桌面实现阶段。
