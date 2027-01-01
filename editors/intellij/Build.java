import java.io.IOException;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.LocalDateTime;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.stream.Stream;
import java.util.zip.ZipEntry;
import java.util.zip.ZipOutputStream;
import javax.tools.ToolProvider;

/**
 * 构建plugin: 在仓库根目录运行 java editors/intellij/Build.java <IDE 的安装目录> [输出目录]
 *
 * 只用 JDK 17 和 IDE 自带的库，不下载任何东西。用要支持的最老版本（2024.1）来构建。
 */
public class Build {
    public static void main(String[] args) throws IOException {
        if (args.length < 1) {
            System.err.println("usage: java editors/intellij/Build.java <IDE install folder> [output folder]");
            System.exit(2);
        }
        Path here = Path.of("editors/intellij").toAbsolutePath();
        if (!Files.isDirectory(here.resolve("src"))) {
            System.err.println("run this in the repository root");
            System.exit(2);
        }
        Path ide = Path.of(args[0]);
        Path out = args.length > 1 ? Path.of(args[1]) : here.resolve("../../target/intellij").normalize();
        Path classes = out.resolve("classes");
        delete(classes);
        Files.createDirectories(classes);

        List<String> jars = new ArrayList<>();
        for (Path p : list(ide.resolve("lib"))) if (p.toString().endsWith(".jar")) jars.add(p.toString());
        for (Path p : list(ide.resolve("plugins"))) {
            String s = p.toString().replace('\\', '/');
            if (s.contains("/plugins/textmate") && s.endsWith(".jar")) jars.add(p.toString());
        }
        if (jars.isEmpty()) {
            System.err.println("not an IDE install folder: " + ide);
            System.exit(2);
        }
        List<String> cmd = new ArrayList<>(List.of("-encoding", "UTF-8", "-proc:none", "-Xlint:deprecation,removal,unchecked", "--release", "17",
                "-sourcepath", here.resolve("src").toString(), // 不写的话，IDE 的库里带的 .java 也会被编译进来
                "-d", classes.toString(), "-cp", String.join(java.io.File.pathSeparator, jars)));
        for (Path p : list(here.resolve("src"))) cmd.add(p.toString());
        if (ToolProvider.getSystemJavaCompiler().run(null, null, null, cmd.toArray(String[]::new)) != 0) System.exit(1);

        // 插件的目录：lib/ 里是代码，textmate/ 里是高亮文件。
        Map<String, Path> jar = new TreeMap<>();
        tree(classes, "", jar);
        tree(here.resolve("resources"), "", jar);
        Path code = out.resolve("xlang.jar");
        zip(code, jar);

        Map<String, Path> all = new TreeMap<>();
        all.put("xlang/lib/xlang.jar", code);
        Path vscode = here.resolve("../vscode").normalize();
        for (String f : List.of("package.json", "language-configuration.json", "pack-language-configuration.json")) {
            all.put("xlang/textmate/" + f, vscode.resolve(f));
        }
        tree(vscode.resolve("syntaxes"), "xlang/textmate/syntaxes/", all);
        Path plugin = out.resolve("xlang-intellij.zip");
        zip(plugin, all);
        System.out.println("plugin: " + plugin);
    }

    static List<Path> list(Path dir) throws IOException {
        if (!Files.isDirectory(dir)) return List.of();
        try (Stream<Path> s = Files.walk(dir)) {
            return s.filter(Files::isRegularFile).sorted().toList();
        }
    }

    static void tree(Path dir, String prefix, Map<String, Path> to) throws IOException {
        for (Path p : list(dir)) to.put(prefix + dir.relativize(p).toString().replace('\\', '/'), p);
    }

    static void zip(Path to, Map<String, Path> files) throws IOException {
        try (OutputStream o = Files.newOutputStream(to); ZipOutputStream z = new ZipOutputStream(o)) {
            for (var f : files.entrySet()) {
                ZipEntry e = new ZipEntry(f.getKey());
                e.setTimeLocal(LocalDateTime.of(1980, 1, 1, 0, 0)); // 时间固定，同样的源码得到同样的包
                z.putNextEntry(e);
                Files.copy(f.getValue(), z);
                z.closeEntry();
            }
        }
    }

    static void delete(Path dir) throws IOException {
        List<Path> all;
        if (!Files.exists(dir)) return;
        try (Stream<Path> s = Files.walk(dir)) {
            all = new ArrayList<>(s.toList());
        }
        java.util.Collections.reverse(all);
        for (Path p : all) Files.delete(p);
    }
}
