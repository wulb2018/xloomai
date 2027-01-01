package com.xloomai.xlang;

import com.intellij.openapi.fileChooser.FileChooser;
import com.intellij.openapi.fileChooser.FileChooserDescriptor;
import com.intellij.openapi.options.Configurable;
import com.intellij.openapi.project.Project;
import com.intellij.openapi.project.ProjectManager;
import com.intellij.openapi.ui.TextFieldWithBrowseButton;
import com.intellij.openapi.vfs.VirtualFile;
import com.intellij.platform.lsp.api.LspServerManager;
import com.intellij.util.ui.FormBuilder;

import javax.swing.JComponent;
import javax.swing.JPanel;
import java.awt.BorderLayout;

/** 设置 → 语言和框架 → X。 */
public final class XConfigurable implements Configurable {
    private TextFieldWithBrowseButton path;

    @Override
    public String getDisplayName() {
        return "X";
    }

    @Override
    public JComponent createComponent() {
        path = new TextFieldWithBrowseButton();
        path.addActionListener(e -> {
            VirtualFile f = FileChooser.chooseFile(new FileChooserDescriptor(true, false, false, false, false, false), path, null, null);
            if (f != null) path.setText(f.getPresentableUrl());
        });
        JPanel top = new JPanel(new BorderLayout());
        top.add(FormBuilder.createFormBuilder()
                .addLabeledComponent("Path to x:", path)
                .addTooltip("Leave empty to look for it in PATH.")
                .getPanel(), BorderLayout.NORTH);
        return top;
    }

    @Override
    public boolean isModified() {
        return !path.getText().trim().equals(XSettings.get().path);
    }

    @Override
    public void apply() {
        XSettings.get().path = path.getText().trim();
        for (Project p : ProjectManager.getInstance().getOpenProjects()) {
            LspServerManager.getInstance(p).stopAndRestartIfNeeded(XServerProvider.class);
        }
    }

    @Override
    public void reset() {
        path.setText(XSettings.get().path);
    }

    @Override
    public void disposeUIResources() {
        path = null;
    }
}
