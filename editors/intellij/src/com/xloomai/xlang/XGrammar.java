package com.xloomai.xlang;

import com.intellij.ide.plugins.PluginManagerCore;
import com.intellij.openapi.extensions.PluginId;
import org.jetbrains.annotations.NotNull;
import org.jetbrains.plugins.textmate.api.TextMateBundleProvider;

import java.util.List;
import java.util.Objects;

/** 语法高亮。文件来自 `editors/vscode/`，构建时复制进插件的 `textmate/`。 */
public final class XGrammar implements TextMateBundleProvider {
    @Override
    public @NotNull List<PluginBundle> getBundles() {
        var plugin = Objects.requireNonNull(PluginManagerCore.getPlugin(PluginId.getId("com.xloomai.xlang")));
        return List.of(new PluginBundle("X", plugin.getPluginPath().resolve("textmate")));
    }
}
