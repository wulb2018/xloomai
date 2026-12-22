package com.xloomai.xlang;

import com.intellij.openapi.application.ApplicationManager;
import com.intellij.openapi.components.PersistentStateComponent;
import com.intellij.openapi.components.State;
import com.intellij.openapi.components.Storage;
import com.intellij.openapi.util.SystemInfo;
import com.intellij.util.EnvironmentUtil;
import com.intellij.util.xmlb.XmlSerializerUtil;
import org.jetbrains.annotations.NotNull;

import java.io.File;

/** 设置对整个 IDE 生效，不跟着项目走：别人的项目不能指定要运行哪个程序。 */
@State(name = "XLanguage", storages = @Storage("xlang.xml"))
public final class XSettings implements PersistentStateComponent<XSettings> {
    /** `x` 的路径。空着表示从 PATH 里找。 */
    public String path = "";

    static XSettings get() {
        return ApplicationManager.getApplication().getService(XSettings.class);
    }

    /** 要运行的 `x`；找不到时是 null。 */
    String find() {
        String p = path.isBlank() ? "x" : path.trim();
        if (new File(p).getParent() != null) return runnable(new File(p));
        String name = SystemInfo.isWindows && !p.contains(".") ? p + ".exe" : p;
        String dirs = EnvironmentUtil.getValue("PATH");
        if (dirs == null) return null;
        for (String dir : dirs.split(File.pathSeparator)) {
            String x = dir.isBlank() ? null : runnable(new File(dir, name));
            if (x != null) return x;
        }
        return null;
    }

    private static String runnable(File f) {
        return f.isFile() && f.canExecute() ? f.getAbsolutePath() : null;
    }

    @Override
    public XSettings getState() {
        return this;
    }

    @Override
    public void loadState(@NotNull XSettings state) {
        XmlSerializerUtil.copyBean(state, this);
    }
}
