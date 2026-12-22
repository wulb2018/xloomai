package com.xloomai.xlang;

import com.intellij.openapi.project.Project;
import com.intellij.openapi.project.ProjectManager;
import com.intellij.openapi.vfs.VirtualFile;
import com.intellij.openapi.vfs.newvfs.BulkFileListener;
import com.intellij.openapi.vfs.newvfs.events.VFileEvent;
import com.intellij.platform.lsp.api.LspServer;
import com.intellij.platform.lsp.api.LspServerManager;
import com.intellij.platform.lsp.api.LspServerState;
import kotlin.Unit;
import org.eclipse.lsp4j.DidChangeWatchedFilesParams;
import org.jetbrains.annotations.NotNull;

import java.util.List;

/** 磁盘上的 X 文件变了（别的程序改的、切换分支……），让服务器重新分析。它不看是哪些文件，所以不列出来。 */
public final class XFileWatcher implements BulkFileListener {
    @Override
    public void after(@NotNull List<? extends @NotNull VFileEvent> events) {
        if (events.stream().noneMatch(XFileWatcher::matters)) return;
        for (Project p : ProjectManager.getInstance().getOpenProjects()) {
            if (p.isDisposed()) continue;
            for (LspServer s : LspServerManager.getInstance(p).getServersForProvider(XServerProvider.class)) {
                if (s.getState() != LspServerState.Running) continue;
                s.sendNotification(x -> {
                    x.getWorkspaceService().didChangeWatchedFiles(new DidChangeWatchedFilesParams(List.of()));
                    return Unit.INSTANCE;
                });
            }
        }
    }

    /** 整个目录被删掉、移走时只有目录的事件。 */
    private static boolean matters(VFileEvent e) {
        VirtualFile f = e.getFile();
        String path = e.getPath();
        return XServerProvider.isX(path.substring(path.lastIndexOf('/') + 1)) || f != null && f.isDirectory();
    }
}
