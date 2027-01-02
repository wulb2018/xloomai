// 写安装包里的 README.md；文档里指向包外的链接改成普通文字。
// 用法：node tools/release/docs.js <包的目录> <版本> <提交> windows|linux|ide
'use strict';
const fs = require('fs');
const path = require('path');

const [root, version, commit, system] = process.argv.slice(2);
const desktop = system === 'ide';
const windows = system === 'windows' || desktop;
const archive = windows ? `x-${desktop ? 'ide-' : ''}${version}-windows-x64.zip` : `x-${version}-linux-x64.tar.gz`;
const check = `你用 X 写的程序归你，不要求为 X 署名。分发程序时，请把 licenses/ 中的第三方声明一起带上。

这是 beta 版，后续版本不保证兼容。程序没有签名。运行前请从可信渠道取得 SHA256SUMS，在下载目录核对本包的 SHA-256。

${windows ? '`Get-FileHash -Algorithm SHA256 .\\' + archive + '`，与 SHA256SUMS 同名条目对照。' :
    '`grep -F "  ' + archive + '" SHA256SUMS | sha256sum -c -`，确认显示 OK。'}`;

const intellij = fs.existsSync(path.join(root, 'editors/xlang-intellij.zip'));

const readme = desktop ? `# X IDE ${version}（Windows x64）

源码提交 ${commit}。在 Windows 11 x64 上测试。需要 Microsoft Edge WebView2 Runtime，VC 运行库已静态链接。

${check}

解压整个目录，运行 App.cmd。保留相邻的工具链、镜像和 guide 目录。许可见 LICENSE 和 licenses/。
` : `# X ${version}（${windows ? 'Windows' : 'Linux'}，64 位）

X 是专门用来写 AI 应用的编程语言。源码提交 ${commit}。许可见 LICENSE 和 licenses/。

**English** Keep this folder somewhere permanent, add it to your PATH, open a new terminal and run \`x --version\`. Then follow the [English manual](docs/manual/en/01-start.md). The rest of this page is in Chinese.

${check}

## 放好

${windows ? `1. 把整个文件夹放到一个固定的地方，例如 \`C:\\x-lang\`，里面直接就是 \`x.exe\`。
2. 把它加进 PATH。打开 PowerShell，运行：

\`\`\`powershell
[Environment]::SetEnvironmentVariable('Path', [Environment]::GetEnvironmentVariable('Path', 'User') + ';C:\\x-lang', 'User')
\`\`\`

3. 关掉所有终端窗口，重新打开，PATH 才会生效。

程序没有签名，第一次运行时 Windows 可能会提示“未知的发布者”。

需要 Windows 10 1809 以上（64 位）。已在 Windows 11 上测试，Windows 10 没有测过。` : `1. 把整个文件夹放到一个固定的地方，例如 \`~/x-lang\`，里面直接就是 \`x\`。
2. 把它加进 PATH。在 \`~/.bashrc\`（用 zsh 的话是 \`~/.zshrc\`）末尾加一行：

\`\`\`bash
export PATH="$HOME/x-lang:$PATH"
\`\`\`

3. 重新打开终端。

需要 x86_64、内核 4.18 以上、glibc 2.28 以上，相当于 RHEL 8、Debian 10、Ubuntu 20.04 和以后的版本。不用另装 OpenSSL。查看 glibc 的版本：\`ldd --version\`。Alpine 不行。`}

三个程序要放在同一个文件夹里：\`x\` 检查、测试、编译，\`xhost\` 运行，\`xtest\` 由 \`x test\` 使用。

## 试一下

\`\`\`${windows ? 'powershell' : 'bash'}
x --version
\`\`\`

看到 \`x ${version}\` 就是装好了。接着照[手册第 1 篇](docs/manual/01-start.md)写第一个程序。

## 里面有什么

| 位置 | 内容 |
|---|---|
| \`docs/manual/\` | [X 语言手册](docs/manual/README.md)，按学习的顺序讲 |
| \`skills/x-lang/\` | 写给大模型看的手册。让 AI 写 X 代码时给它；用 Claude Code 的话，把这个文件夹复制到 \`~/.claude/skills/\` |
| \`spec/\` | 语言规范和示例程序（\`spec/examples/\`） |
| \`editors/x-lang.vsix\` | VS Code、Cursor 的插件：高亮、错误提示、补全、跳转 |
${intellij ? '| `editors/xlang-intellij.zip` | IDEA、GoLand、PyCharm 等 JetBrains 付费版 IDE（2024.1 以后）的插件 |\n' : ''}| \`licenses/\` | 程序里用到的第三方代码的许可声明 |

装 VS Code 的插件：\`code --install-extension editors/x-lang.vsix\`，然后重新加载窗口。Cursor 用 \`cursor --install-extension\`。
${intellij ? '\n装 JetBrains 的插件：设置 → 插件 → 齿轮图标 → “从磁盘安装插件…”，选 `xlang-intellij.zip`（不用解开），重启 IDE。\n' : ''}
插件靠 PATH 找到 \`x\`。找不到时，在编辑器的设置里写明 \`x\` 的完整路径。

## 更新和卸载

更新：先关掉编辑器和正在运行的 X 程序，再用新的文件夹换掉旧的。

卸载：删掉这个文件夹，再把它从 PATH 里去掉。存过 key（\`xhost key\`）的话，先用 \`xhost key list\` 查看，用 \`xhost key remove 名字\` 删除，它们存在${windows ? ' Windows 的凭据管理器' : ' \`~/.xloom/keys\` '}里。
`;
fs.writeFileSync(path.join(root, 'README.md'), readme);

let cut = 0;
// 只改正文里的链接。代码里的 `json.decode[Reply](body)` 样子和链接一样，围栏代码块和行内代码都要跳过。
const prose = (text, link) => {
    let fence = '';
    return text.split('\n').map((line) => {
        const mark = (line.match(/^\s*(`{3,}|~{3,})/) || [])[1];
        if (fence) {
            if (mark && mark.startsWith(fence) && line.trim() === mark) fence = '';
            return line;
        }
        if (mark) {
            fence = mark;
            return line;
        }
        return line.replace(/(?<!`)(`+)(?!`).*?(?<!`)\1(?!`)|\[([^\]\n]*)\]\(([^)\s]+)\)/g,
            (all, code, label, to) => code ? all : link(all, label, to));
    }).join('\n');
};
const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const file = path.join(dir, entry.name);
        if (entry.isDirectory()) walk(file);
        else if (entry.name.endsWith('.md')) {
            const old = fs.readFileSync(file, 'utf8');
            const now = prose(old, (all, text, to) => {
                if (/^(https?:|#|mailto:)/.test(to)) return all;
                const at = path.resolve(dir, decodeURI(to.replace(/#.*/, '')));
                const inside = !path.relative(path.resolve(root), at).startsWith('..');
                if (inside && fs.existsSync(at)) return all;
                cut++;
                return text;
            });
            if (now !== old) fs.writeFileSync(file, now);
        }
    }
};
walk(root);
console.log(`${path.basename(root)}: changed ${cut} links that point outside the package to plain text`);
