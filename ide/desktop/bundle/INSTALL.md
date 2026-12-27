# 本机签名安装、更新和回退

`x-install` 管理一个本机前台产品。它和 [X 控制器](../../controller/updates.x) 在两个代码槽之外，换版时保持不动。控制器负责确认内容、兼容性和每一步的决策。[运行时](../../../runtime/core/LAUNCHER.md) 负责验签、独占、存储和切换。原生适配器持有信任登记、接收操作者的确认并检查真实子进程。

## 部署准备

从仓库根运行，工具和依赖事先离线准备好。Windows 程序名带 `.exe`。

```text
cargo build -p x --locked --offline
cargo build --locked --offline --manifest-path ide/desktop/bundle/Cargo.toml --target-dir target --bin x-install
target/debug/x build ide/controller --locked --offline --out target/controllers
```

为每个产品准备以下目录。由受信维护者部署，不能由候选包、项目、网页、插件或模型提供。稳定目录、安装根、临时目录及其上级路径需要相应的写入保护。只安装已核准可在本机账户执行的程序。此工具不隔离本机代码，也不代替系统权限管理。

```text
stable/
  x-install                 来自 target/debug
  controller.Updates.xs     来自 target/controllers
  controller.Updates.tools.json
  product.json              独立登记
  store/                    预先创建的私有空目录，保留安装状态
  work/                     正常启动的工作目录，首次 run 时创建并保留
```

按[发行核验约定](../../../runtime/core/RELEASE.md)准备 `application` 包，用外部签名方和目标机独立探测结果登记。控制台入口是用本版 [x-launch](README.md) 封装好的本机程序。Windows IDE 入口为 `xstudio.exe`，从桌面包取程序、镜像、说明和指南，不带开发用 .cmd。签名清单中路径小写，程序角色为 executable，.xs 为 library 并逐个锁定，其余为 asset。系统依赖逐个列为 provided。内置编辑器的导出应用使用自己的部署入口，不能作为桌面本体进行健康检查。

`product.json` 的字段如下。示意值须全部换成真实登记。发布者为 P-256 公钥的 x、y 各 32 字节拼接。公钥和 SHA-256 均使用小写十六进制。每个新版本单独登记，同时保留需要回退的旧版本及其许可，版本和整包摘要不能重复。

```json
{
  "installation": "本机文字统计",
  "product": "count",
  "publisher": "<128 位十六进制公钥>",
  "executables": ["<核准程序的 SHA-256>"],
  "provided": {"<目标机实际依赖名>": "<独立核对的版本>"},
  "editions": [
    {"version":"v1","archive":"<签名整包的 SHA-256>","schema":"count-v1","permissions":[]},
    {"version":"v2","archive":"<新版签名整包的 SHA-256>","schema":"count-v1","permissions":[]}
  ]
}
```

每次操作前维护者应确保登记和目标机一致。不得照抄包内声明生成信任表。权限说明参与确认和提案摘要，不据此向应用授予能力。权限差异要逐条核对，运行时继续独立放行。只接受新旧数据格式标识相同的更新。备份和转换只涉及安装身份配置。项目、历史、凭据和工作目录独立保存，不随恢复切换。

## 操作

命令以稳定目录内的程序为准。每次读完输出后人工核对产品、安装、来源、权限、版本和操作，再用该次 `ticket` 替换相应占位符。确认值是展示内容的摘要，不能当作身份凭证。只在受信本机终端执行，不要把控制器或自动确认交给对话工具。

```text
x-install inspect v1.pkg
x-install install v1.pkg TICKET1
x-install current
x-install run hello
x-install offer change2 v2.pkg
x-install apply change2 TICKET2
x-install current
x-install review change2 rollback
x-install rollback change2 TICKET3
x-install current
```

- `inspect` 核验首次安装。确认后先在临时目录启动检查，通过后才发布首个活动指针。`run` 持有产品锁等到前台应用结束。退出后再更新，不能同时运行第二个受管实例。
- `offer` 的操作名必须唯一。它登记提案并展示确认信息，不启动候选。用 `review change2` 刷新。应用时依次确认、展开、备份、转换、切换、核验健康、提交。修订、权限说明或操作方向发生变化时必须重新确认。只能操作当前提案，后续提案会取代旧提案。
- 健康检查只看本次新起的子进程，等待最多 25 秒。控制台会激活镜像、绑定入口并检查缺失依赖，不调用业务 main。Windows 桌面用临时配置启动隐藏 WebView2，收到 X 窗口方案后关闭隐藏窗口，不显示托盘。支持退出通知时，检查进程在原 25 秒总时限内最多再等 9 秒，让本次 WebView2 释放临时配置。无通知或等待超时时仍尝试清理。临时配置清理失败不会报告就绪。普通 IDE 关闭不等待这项通知。检查用独立临时工作目录，正常运行用 work，禁止在代码槽存放缓存或用户文件。约定退出码 72 只适用于核准过的启动协议，不能用来证明任意程序可信。
- 失败或中断时先用 `review change2` 和 `current` 核实结果。若已恢复，apply 仍报目标未启用。若只展开了文件，可重新确认后继续。若切换未确认，请重新查看回退方向并确认，不会根据旧进程的检查结果再次启动候选。恢复本身中断、安装文件异常或配置不一致时需人工检查，保留现场。不要重放旧确认、手改 head 或清空目录。
- 这是独立的本机安装入口，默认开发包仍由 pack.cmd 生成。服务管理、远程分发、签名密钥管理和任意用户数据迁移不在此入口内。
