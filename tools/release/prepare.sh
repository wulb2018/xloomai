#!/usr/bin/env bash
# 在源码根目录准备工具链的文档和插件，之后再用 docs.js 生成说明。
set -euo pipefail
if [[ $# != 1 && $# != 2 ]]; then
    echo 'usage: prepare.sh <directory> [IntelliJ plugin zip]' >&2
    exit 2
fi
dest=$1
mkdir -p "$dest/editors" "$dest/docs" "$dest/skills"
cp LICENSE "$dest/"
cp -r docs/manual docs/errors "$dest/docs/"
cp -r skills/x-lang "$dest/skills/"
cp -r spec "$dest/"
node editors/vscode/pack.js "$dest/editors/x-lang.vsix"
if [[ $# == 2 ]]; then cp "$2" "$dest/editors/xlang-intellij.zip"; fi
