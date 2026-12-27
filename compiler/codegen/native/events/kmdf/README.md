# R38 Windows x64 合成计数设备

按 [驱动边界](../../../../../spec/driver-boundary.md) 验证单个根枚举设备。硬件 ID 为 `Root\XloomR38`，服务 XR38，Windows 11 x64 26100 起，KMDF 1.35。仅供授权的可恢复隔离来宾。本轮仅 Linux 组在专用断网 Windows 来宾内构建、检查和执行。无设备接口、IOCTL、用户缓冲区、真实硬件或外部事件输入。

## 从仓库根目录构建

使用 Windows PowerShell 或 pwsh、Python 3.10 以上、VS 2022 x64 C++ 工具、SDK 和 WDK 10.0.26100.0（含 KMDF 1.35、InfVerif）。脚本按默认 Windows Kits 目录和 vswhere 查找工具。先确认当前仓库与构建工具可信。

```powershell
cargo build --offline -p x
if ($LASTEXITCODE) { throw 'x build failed' }
$build = '.\compiler\codegen\native\events\kmdf\build.ps1'
& $build
& $build -FailAdd
```

每次输出新的 target/r38/normal 或 fail-add 子目录，最后一行是绝对路径。package 下为 XR38.sys、UTF-16LE 的 XR38.inf。其余文件包括调试符号 XR38.pdb、映射 XR38.map、反汇编 event.asm、头文件 count.h、对象、inspection.txt 和 SHA256.txt。可在该输出目录核对文件。

```powershell
Get-Content SHA256.txt | ForEach-Object {
    $expected, $file = $_ -split '  ', 2
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expected) { throw $file }
}
Get-AuthenticodeSignature .\package\XR38.sys
```

构建不生成目录签名文件、不签名、不注册设备、不加载。INF 的 CatalogFile 预留给隔离验收阶段。两版同名、同硬件 ID，不能混用或同时部署。重复构建的时间戳、PDB 和路径可能改变摘要。分别保留签名前后证据。

## 入口、事件与回收

- [emit.py](../emit.py) 调用 x native 检查 count.x，仅生成 I64 加法。event.c 负责增量、溢出、代、序号及在途检查。driver.c 是非 X 的 KMDF 适配层。无运行时堆、异常跨界、用户态宿主或通用 X 内核后端。MSVC x64 /kernel /GS /W4 /WX。只在 WDF 头内部忽略对齐填充告警 C4324。
- FxDriverEntry 绑定 WDF，DriverEntry 注册 PnP。AddDevice 建立框架清零的设备上下文，再创建以设备为父对象的等待锁和单个工作项。初始化失败直接返回失败，由框架回收已创建的子对象。FailAdd 在两项资源创建后返回 STATUS_INSUFFICIENT_RESOURCES，未进入 D0，不应有 ready 或计数。
- 每次 D0Entry 分配驱动本次驻留期间唯一的正代号，PREPARE、PUBLISH 后投递一次。Count 在 PASSIVE_LEVEL 依次提交 1 到 10。BEGIN 与 FINISH 分开持锁，完成必须回送原代与序号。D0Exit 先持锁 STOP，放锁后由电源回调 [WdfWorkItemFlush](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdfworkitem/nf-wdfworkitem-wdfworkitemflush)。工作项不重排，不等待自己。已有借用可完成，迟到申请拒绝。排空后才 QUIESCED、RELEASE。没有定时器、独立线程、请求队列或待手工释放的池分配。
- D0Exit 只结束本代。设备移除时框架销毁子对象和设备，最后驱动卸载。只观察销毁回调，不假定兄弟销毁顺序。不同加载周期的代号可以重用，记录时附加载批次。
- 本次正常版映射表含 WdfFunctions_01035 和 x_transition，直接导入仅 WDFLDR.SYS、ntoskrnl.exe。event 状态 40 字节、8 字节对齐，四个 I64 和两个 32 位字段。x64 调用参数为 RCX、EDX、R8、R9，返回 EAX。event.asm 未见调用、压栈或向量指令。展开表显示 Count、Stop 各分配 0x50 并另保存一个寄存器，AddDevice 分配 0x100 并另保存一个寄存器。未测框架调用链栈峰值。

## 隔离验收

先核对来宾版本、可恢复检查点、签名和加载授权、有效的调试通道及匹配的 PDB。前置不足即停在静态检查。观察内核调试输出 IHVDRIVER 的 INFO 级别、前缀 XR38。无可见输出不能推断成功。INF 本身不会创建根设备实例。只在获准来宾按现行策略创建匹配的合成设备。

1. 正常运行等待 10 个事件。序号与增量均 1 至 10，总数依次为 1、3、6、10、15、21、28、36、45、55。每个 rc 和 irql 都应为 0。
2. 停止后核对 flushed 的 accepted=10、rejected=0、total=55、pending=0、release=0。提前停止可只出现前缀，允许拒绝一个迟到事件。记录 stop 时的 pending。不能把未命中竞态写成已覆盖。
3. 再启动检查新代重新计数。移除设备检查 work destroyed、lock destroyed、device destroyed（stage=4、pending=0）及 unload。重复启动和移除，核对没有旧代交付。
4. 在独立还原点复验 FailAdd。确认实际装载的是失败版，观察 injected add failure，子对象销毁、设备 stage=0、pending=0。确认恢复后正常版可再次运行。任何卡住、蓝屏、未排空或证据缺失都记录为未通过，保留调试记录并由隔离环境负责人恢复。

最初交接时只完成目标构建和静态验收。后续证据见下文，未证明生产签名资格。

## 仅隔离验收的 Observe 版本

2026-12-27，Linux 组已在独立断网来宾完成原正常版六轮、初始化失败版两轮与还原复验。PnP 重启时出现 unload，不能证明同一实例重新进入 D0。以下是另一个源码候选，尚未在来宾构建或执行。所有驱动相关构建、签名、检查与运行仅交 Linux 组在专用断网 Windows 来宾中执行，前文构建命令也受此限制。不要在宿主、WSL、云端尝试。缺少本轮授权、工具链、可恢复检查点或调试通道时停下并报告。

在来宾仓库根目录使用上文工具链及可信的 target/debug/x.exe，执行下列命令。与正常版和 FailAdd 版分别隔离，不能混用同名包。记录代码提交、实际签名后摘要、对应 PDB、DriverStore 核对及完整 XR38 时间序列。

```powershell
& .\compiler\codegen\native\events\kmdf\build.ps1 -Observe
```

只放一个合成设备。先开始采集再让设备正常启动，保持来宾系统 S0，不主动重启或移除设备。Observe 使用 IdleCannotWakeFromS0，向 KMDF 请求约 1 秒空闲后进入设备 D3。实际时机由系统决定。每次从独立基线开始，首条 ready 后观测 15 秒，最多三次。未命中须记录原因，禁止无限重试或放宽断言。

1. 同一次 add 后首个 entry 的 index=1。首代 Count 只受理增量 1，在 BEGIN 后放锁，armed 后等待通知最多 5 秒。真实 D0Exit 执行 STOP，必须有 pending=1 和 rc=0，随后通知工作项再 flush。gate status=00000000，原票 FINISH 的 seq=1、total=1、rc=0。若 gate 超时 00000102、首回调未受理或停止时 pending=0，不算在途命中。
2. 第一次 flush 后停止入口显式再投递一次真实工作项，晚于 STOP 且早于 QUIESCED。late enqueue 后只应出现同代 reject rc=1（X_PHASE），第二次 flush 完成后 accepted=1、rejected=1、total=1、pending=0、release=0。这是验收注入的迟到回调，不是系统自然重投。
3. 首次退出目标必须为设备 D3，不是 D3Final。独立工作项延迟 250 ms，调用 [WdfDeviceStopIdle](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdfdevice/nf-wdfdevice-wdfdevicestopidle) 时 WaitForD0=FALSE。接受成功或 STATUS_PENDING，约 1 秒后配对 ResumeIdle，必须看到 wake balanced。请求成功本身不足以证明重入。第二次 entry 必须 instance 相同、index=2、gen 增大，之间无新 add、销毁或卸载。异步请求的返回日志可能晚于 entry。新代从 1 数至 10，累计 55，排空 accepted=10、rejected=0、pending=0、release=0。不再请求唤醒。
4. 完成后按批准流程移除，确认 wake drained、工作项和锁销毁、设备 stage=4、pending=0 及 unload。若平台拒绝 S0 idle、未出现第二次 entry、触发 PnP 重建或日志不全，分别记录各项未覆盖。不得手工调用 D0 回调代替电源转换。显式等待有界，框架 flush 仍依赖回调正常结束。外部观测超时不是释放证明，卡住时由隔离环境责任人保存现场并按已有授权恢复。
