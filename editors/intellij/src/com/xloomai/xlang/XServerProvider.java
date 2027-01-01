package com.xloomai.xlang;

import com.intellij.execution.configurations.GeneralCommandLine;
import com.intellij.icons.AllIcons;
import com.intellij.notification.NotificationAction;
import com.intellij.notification.NotificationGroupManager;
import com.intellij.notification.NotificationType;
import com.intellij.openapi.options.ShowSettingsUtil;
import com.intellij.openapi.project.Project;
import com.intellij.openapi.util.Key;
import com.intellij.openapi.vfs.VirtualFile;
import com.intellij.platform.lsp.api.LspServer;
import com.intellij.platform.lsp.api.LspServerSupportProvider;
import com.intellij.platform.lsp.api.ProjectWideLspServerDescriptor;
import com.intellij.platform.lsp.api.customization.LspFormattingSupport;
import com.intellij.platform.lsp.api.lsWidget.LspServerWidgetItem;
import org.jetbrains.annotations.NotNull;

import java.nio.charset.StandardCharsets;

/** 打开 X 的文件时启动 `x lsp`。语言规则都在服务器里，这里一条也没有。 */
public final class XServerProvider implements LspServerSupportProvider {
    /** 提示过的那个路径。改了设置才会再提示。 */
    private static final Key<String> WARNED = Key.create("xlang.warned");

    /** 服务器只看文件名，也只处理保存在本机的文件。 */
    static boolean isX(@NotNull VirtualFile file) {
        return file.isInLocalFileSystem() && !file.isDirectory() && isX(file.getName());
    }

    static boolean isX(@NotNull String name) {
        return name.endsWith(".x") || name.equals("x.pack");
    }

    @Override
    public void fileOpened(@NotNull Project project, @NotNull VirtualFile file, @NotNull LspServerStarter starter) {
        if (!isX(file)) return;
        String x = XSettings.get().find();
        if (x == null) {
            warn(project);
            return;
        }
        project.putUserData(WARNED, null);
        starter.ensureServerStarted(new Descriptor(project, x));
    }

    @Override
    public LspServerWidgetItem createLspServerWidgetItem(@NotNull LspServer server, VirtualFile current) {
        return new LspServerWidgetItem(server, current, AllIcons.FileTypes.Text, XConfigurable.class);
    }

    private static void warn(Project project) {
        String path = XSettings.get().path;
        if (path.equals(project.getUserData(WARNED))) return;
        project.putUserData(WARNED, path);
        String text = path.isBlank()
                ? "x is not in PATH. Add its folder to PATH and restart the IDE, or set its path in the settings."
                : "The path in the settings is not a program that can run: " + path;
        NotificationGroupManager.getInstance().getNotificationGroup("X")
                .createNotification("X compiler not found", text, NotificationType.WARNING)
                .addAction(NotificationAction.createSimpleExpiring("Open settings",
                        () -> ShowSettingsUtil.getInstance().showSettingsDialog(project, XConfigurable.class)))
                .notify(project);
    }

    private static final class Descriptor extends ProjectWideLspServerDescriptor {
        private final String x;

        Descriptor(Project project, String x) {
            super(project, "X");
            this.x = x;
        }

        @Override
        public boolean isSupportedFile(@NotNull VirtualFile file) {
            return isX(file);
        }

        @Override
        public @NotNull GeneralCommandLine createCommandLine() {
            return new GeneralCommandLine(x, "lsp", "--stdio").withCharset(StandardCharsets.UTF_8);
        }

        @Override
        public @NotNull String getLanguageId(@NotNull VirtualFile file) {
            return file.getName().equals("x.pack") ? "x-pack" : "x";
        }

        /** 不写明的话，IDE 不会用服务器来格式化。 */
        @Override
        public LspFormattingSupport getLspFormattingSupport() {
            return new LspFormattingSupport() {
                @Override
                public boolean shouldFormatThisFileExclusivelyByServer(@NotNull VirtualFile file, boolean ideCan, boolean serverAsks) {
                    return file.getName().endsWith(".x");
                }
            };
        }
    }
}
