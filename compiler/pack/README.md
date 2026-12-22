# X 包管理

`x build` 在读源码前解析每个根包的依赖。只想准备依赖时使用 `x-pack`，它读取清单、核对包名与版本、检测循环、下载 Git 依赖并写锁。源码的名字、类型和效应由后续编译阶段检查。语法见 [grammar.md 第 8 节](../../spec/grammar.md)，依赖规则见 [modules.md 第 1.4 节](../../spec/modules.md)。

## 使用

在自己的包目录下运行，命令假定可执行文件在 PATH 中。也可以从正式仓库运行 `cargo run -p x_pack -- <选项> <包目录>`。Git 依赖需要系统安装 Git。首次下载前应确认清单中的源可信。

```text
pack photo_tools @1.4.0
depend acme_canvas @2.1 from git "../acme_canvas" tag "v2.1.0"
depend shapes from path "../shapes"
```

```powershell
x-pack
x build . --locked --offline --out build
```

| 参数 | 行为 |
|---|---|
| 默认 | 复用与依赖名路径、版本要求、源和选择器匹配的锁定提交。缺少缓存时取回原提交。解析成功后按需更新锁 |
| `--locked` | 要求存在完整匹配的锁。允许下载已锁定的提交，禁止改锁 |
| `--offline` | 只读本地路径及锁定的 Git 缓存。可与 `--locked` 合用，此时解析不写文件 |
| `--update` | 重新解析所有 Git 选择器，不能同时指定上面两个选项 |

- `x-pack` 接受一个包目录或清单文件，默认当前目录。`x build` 支持相同的三个选项。已解析的包可离线运行 `x check` 和 `x lower`。
- 本地路径相对声明依赖的包根目录解析。Git 地址可以是本地仓库路径、file URL、HTTPS、HTTP、SSH 或 Git 协议地址。使用 Git 的凭据管理，不在 URL 里写口令。未指定选择器时取 HEAD。`branch` 和 `tag` 分别限定分支和标签。`rev` 使用完整或能唯一识别提交的十六进制提交号，至少 4 位。短号需要获取各分支和标签的历史。
- Git 仓库根目录要有 x.pack。只从 Git 对象导出普通的 .x 和 x.pack 文件。Git 包的路径依赖必须位于该仓库内，Git 包不能通过其他 Git 地址读取本机仓库。子模块不自动拉取。
- 版本号必须满足同主版本且不低于要求。主版本为 0 且指定次版本时，次版本必须相同。清单格式错误见 X0150，依赖不可用见 X0151，循环见 X0152。命令成功返回 0，解析失败返回 1，用法错误返回 2。

## 权限的写法

```
allow net "api.example.com:443"
allow key "model"
allow key "model" for forecast
```

`allow net` 见 [net.md](../../spec/net.md) 第 3 节。`allow key` 写明这个包要用宿主保管的哪个 key，方案见 [host-keys.md](../../../design/host-keys.md)。名字是 1 到 64 个字符，只用小写字母、数字、`-`、`_`，第一个是字母或数字，写错报 X0150。读出来放在 `Pack::keys` 里，授予依赖的规则和 `allow net` 一样，由语义分析检查。

## 锁和缓存

根包的 `x.lock` 统一记录直接和传递依赖，建议随项目提交。第一行是 `x.lock 1`，后续各行按依赖名路径排序，以制表符分隔八列。

| 列 | 内容 |
|---|---|
| 1–3 | 用点连接的依赖名路径、实际版本、版本要求 |
| 4–5 | path 或 git、清单中声明的路径或地址 |
| 6–8 | 选择器种类、选择器值、完整 Git 提交号 |

同一个根包同时只有一个程序在解析依赖，后来的等前一个做完，等的时候在标准错误里写一行。`--locked --offline` 不写文件，不用等。

缺省值为 `-`。本地路径使用工作区当前源码，锁记录其版本，不冻结文件内容。相同目录只展开一次，依赖按名字排序后遍历。仅在整张依赖图解析成功后才替换锁文件，后续的源码检查和链接不参与锁文件事务。

`.x/<提交号>/` 是本地源码缓存，按可信的只读构建输入使用。缓存命中时不重新从 Git 校验文件内容。不要直接修改缓存或把缓存纳入版本控制。怀疑缓存损坏时移走对应缓存目录，再执行 `x-pack --locked` 取回锁定版本。

## Rust 接口

`x_pack::manifest::parse` 和语义分析器使用同一清单解析器。`x_pack::resolve(&root, Options::default())` 返回 Resolution。用 `dependency(parent_root, name)` 按声明者查找实际目录，或通过 `packages` 遍历已解析的包。每个根包只需解析一次。
