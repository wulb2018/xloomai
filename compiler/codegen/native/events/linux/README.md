# XR38L　隔离 Linux 外部模块

218 源码候选。只有 Linux 组在获准、可还原、本机 Hyper-V 断网 Linux 来宾中构建、检查、按策略签名和运行。禁止在日用系统、WSL、云端或 Windows 来宾试驱动。没有接入 Cargo、默认内核构建、启动项或安装流程。仅支持本轮 x86_64 合成事件，无硬件绑定、设备节点、用户数据、外部回调注册或自重投。

## 来宾准备与构建

初选 Ubuntu 26.04.1 amd64，7.0.0-30-generic 仅为预期。先记录检查点、断网状态、来宾版本、实际 uname -r、/proc/version、内核配置、模块加载和卸载能力、工具链、符号版本、签名强制策略、可信签名来源、内核日志采集方式和初始 taint。缺匹配的完整构建树、批准的签名路径或恢复能力时报告缺项。使用与内核一致的工具链和必要的 kbuild 参数，不能忽略 modpost 错误。

在来宾普通账户的仓库根目录执行。需要 Python 3、可信的同版本 Linux x、make、对应内核开发包、binutils 和 kmod。源文件使用 LF，路径不含空白。X 可由来宾内既有离线工作区构建提供，不能用其他环境预生成的驱动对象替代。下列步骤使用新目录，emit.py 只接受 count.x 的已检查单步加法，拒绝覆盖头文件。

```sh
set -eu
test "$(uname -m)" = x86_64
K=/lib/modules/$(uname -r)/build
test -s "$K/Module.symvers"
test -s "$K/include/generated/autoconf.h"
grep -Fx "#define UTS_RELEASE \"$(uname -r)\"" "$K/include/generated/utsrelease.h"
S=compiler/codegen/native/events
D=$(mktemp -d "$HOME/xr38.XXXXXXXX")
printf 'build=%s\n' "$D"
cp "$S/linux/Kbuild" "$S/linux/source.c" "$S/event.c" "$S/event.h" "$D/"
python3 "$S/emit.py" --x "${X_BIN:-target/debug/x}" \
    --target x86_64-unknown-linux-gnu --out "$D/count.h"
sha256sum "$S/count.x" "$S/emit.py" "$D/"*
make -C "$K" M="$D" V=1 modules
modinfo "$D/xr38.ko"
readelf -h "$D/xr38.ko"
nm -u "$D/xr38.ko"
sha256sum "$D/xr38.ko"
```

[外部模块](https://docs.kernel.org/kbuild/modules.html)分开编译平台适配层 source.o 和共享 event.o，只有后者引入生成的 count.h。用户态目标名只供 emit.py 校验纯数值子集。ELF 架构、编译选项、符号及 vermagic 由实际 kbuild 决定。记录 X 版本、提交、构建日志和调试符号。[模块许可标记](https://docs.kernel.org/process/license-rules.html)保守按非 GPL 兼容处理，不授予项目新许可。预期外部模块及非 GPL taint，须获环境允许。遇 GPL-only 符号或策略拒绝即停，不改标记规避。按来宾批准的[签名流程](https://docs.kernel.org/admin-guide/module-signing.html)处理最终文件，再核对签名者、摘要和 vermagic。不得为验收关闭保护、强制加载或强制卸载。

## 有界验收

仅在上述来宾、完成授权检查后由 Linux 组逐轮操作。先开始采集带单调时间的内核日志，保存完整上下文。以已获准的管理身份使用 `insmod "$D/xr38.ko" mode=0 generation=101`，后续轮次按表替换两个参数。每轮检查命令结果和 /sys/module/xr38 是否存在。成功加载后单独执行 `rmmod xr38`，确认模块消失再做下一轮。发布前失败应直接消失，不执行卸载。不要自动循环。代号为外部指定的正数日志标签，卸载后无持久计数器。

| generation / mode | 预期 XR38L 顺序 |
| --- | --- |
| 101 / 0 | init、prepare、publish。真实工作项按 1 至 10 逐项 begin 和 finish，累计 1、3、6、10、15、21、28、36、45、55。loaded 后卸载触发 stop pending=0，再走迟到和排空，accepted=10 rejected=1 total=55。 |
| 102 / 1 | 第一个 begin 后由初始化线程 stop pending=1，门收到通知 signalled=1，原票 finish seq=1 total=1。迟到和排空后 accepted=1 rejected=1 total=1，此后才有 loaded。卸载仅释放已排空实例。 |
| 103 / 2 | prepare 后 injected before_publish，stop pending=0，joined，drain 三计数均零，release、freed 后初始化返回 -EIO。无 publish、begin、inject late、loaded 或 unload。签名或链接拒绝不算命中。 |
| 104 / 0 | 在同一来宾重装，首票从 1 开始，再次累计 55，完整卸载。按批准计划还原并核对模块、签名状态及环境。 |

- 所有 stop 应 rc=0 repeat=0。唯一投递方是模块入口和退出路径。正常生产停止后先同步收完原工作项。两个成功模式分别再投递一次延迟一拍的诊断事件，通过 [flush_delayed_work](https://docs.kernel.org/core-api/workqueue.html) 促成实际回调，必须依次出现 inject、reject late=1 rc=1 stage=3，再排空。禁止将此解释为系统自行重投。没有直接调用回调。joined waited=0 可能表示已空闲。
- 所有 drain 必须 pending=0 rc=0，release stage=4 rc=0 checks=1，随后 freed。成功加载的两类路径还须见 unload 和内核移除成功。卸载日志本身不足以证明代码段已卸载。出现异常、警告、意外 taint、漏日志或卸载后事件时记录失败。
- mode=1 初始化等受理至多 3 秒，工作项等放行至多 5 秒，均不持锁。未命中、门超时或错误票不能计通过。同步排空仍取决于内核调度，外部每次操作以 15 秒为观察界限。卡住时保存现场、按授权恢复，不以超时宣告释放，不强制移除。没有物理中断、系统电源、跨实例代号持久性或生产发布结论。
