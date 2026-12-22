# X 的极简 IDE

双击 `xide.exe` 打开一个小窗口：一个输入框，一个语音按钮。说出想要什么，它用大模型写出 X 应用，检查、测试、编译，然后运行起来，给你一个打开网页的按钮。

目前只有 Windows 版。设计见外层目录的 `design/ide-mvp.md`。

## 第一次用

窗口里不填 key。在终端（PowerShell）里运行一条命令，按提示粘贴 key，粘贴时不显示：

| 要设置什么 | 命令 |
|---|---|
| 用 Claude 写应用 | `xideset claude` |
| 用 OpenAI 兼容的大模型 | `xideset openai --url https://地址/v1 --model 模型名` |
| 语音输入（OpenAI 兼容的转写接口） | `xideset voice --url https://地址/v1 --model 模型名` |
| 看现在的设置 | `xideset show` |

没设置就发一句话，窗口会显示这些命令，带完整路径，点按钮就能复制。

key 存在 Windows 的凭据管理器里，只会发给设置时写的那个地址。不把 key 写成命令的参数，是因为 PowerShell 会把输过的命令原样存进历史文件。

默认的 Claude 模型是 `claude-opus-5-6`，它要求账号允许保留 30 天数据；不允许时用 `--model claude-opus-5-5`。模型拒绝回答时，服务会自动换另一个 Claude 模型接着答。

## 怎么用

- 回车发送，Shift+回车换行，Esc 停止。
- 正在做的时候也能接着打字，会当作补充要求。
- 语音按钮按一下开始，再按一下结束，听写出来的字放进输入框，看过再发。
- 应用要联网、要用别的 key、要让别的电脑也能打开时，会先问你。同意过的不再问。
- 关掉窗口，应用也一起停。

## 东西放在哪里

都在 `%USERPROFILE%\xloom` 里：

| 路径 | 内容 |
|---|---|
| `settings.json` | 地址和模型名，没有 key |
| `apps/<名字>/` | 应用的源码 |
| `build/<名字>/<编号>/` | 编译结果 |
| `state.json` | 正在做哪个应用、同意过哪些权限、最近提过的要求 |

## 安全上的边界

- 大模型只能动正在做的那个应用的目录，只能写 `x.pack` 和 `.x`、`.md`、`.txt`、`.json`，不能启动别的程序，不能下载别人的代码。
- 应用跑在单独的宿主进程里，只有你同意过的权限。权限记在 `state.json`，不在应用的目录里，大模型改不到。
- 应用用 key 时由宿主在发请求时填上，应用和大模型都读不到。
- 应用自己规定要人同意的操作（`draft`），由你按按钮，大模型不能代替。

## 开发

`ide/` 单独成一个 cargo 工作区，有自己的 `Cargo.lock`：依赖多，不拖慢仓库的全量测试。改了 `ide/`，或者改了 `x build --json`、`xhost --control`，要在这里另外运行测试。

```sh
cargo build --bin x --bin xhost --bin xtest   # 在仓库根目录，先编译要调用的程序
cd ide && cargo test                          # 不联网，不用 key
bash ide/dist.sh                              # 在仓库根目录，打包到 ide/dist/X/
```

| 文件 | 内容 |
|---|---|
| `src/win/` | 窗口，直接用 Win32 |
| `src/ui.rs` | 窗口和后台之间传的消息 |
| `src/agent.rs`、`src/prompt.md` | 写应用的循环、给大模型的说明和工具。语法手册用的是 `skills/x-lang/` |
| `src/model/` | 两种大模型接口 |
| `src/apps.rs` | 应用的文件，调用 `x` |
| `src/host.rs` | 控制 `xhost` |
| `src/voice.rs` | 语音输入。录音是运行时侧的 `runtime/mic` |
| `src/settings.rs`、`src/bin/xideset.rs` | 设置和 key |
| `tests/loop.rs` | 从一句话到应用运行、换版本，走一遍真的程序，只有大模型是假的 |

开发时用的环境变量：`XIDE_HOME` 换数据目录，`XIDE_BIN` 指定 `x`、`xhost`、`xtest` 在哪个目录，`XIDE_KEY_GROUP` 换一组 key（**测试时一定要换**），`XIDE_THEME=dark` 或 `light` 换深浅色。
