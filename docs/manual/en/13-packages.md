# 13. Packages and deployment

As a program grows, you split it into directories, use other packages, and run the compiled result elsewhere. This chapter covers all three.

## A directory is a module

A package is a directory with an `x.pack`. Inside it, every directory that directly contains `.x` files is a **module**:

- Files in the same directory see each other without any import.
- For another directory, write `use package.directory` first and then `directory.name`. The declaration there must be `pub`.
- If names clash or are too long, rename with `as`: `use tools_common.style as look`.
- Directory names may contain only lowercase letters, digits and underscores.

A single `.x` file outside a package can run too, but it only has the standard library, cannot use the network and does not see the files next to it. So create a package once you have more than one file. `x new` does it for you.

## Using other packages

Here are two packages. `tools_common` holds shared functions, one of them in a subdirectory:

```pack tools_common/x.pack
pack tools_common @1.2.0
/// Shared functions.
```

```x tools_common/hello.x
/// A greeting.
/// name: the person's name
pub fn hello(name: String) -> String {
    return "Hello, \{name}"
}
```

```x tools_common/style/box.x
/// Puts square brackets around a line.
/// line: a line of text
pub fn box(line: String) -> String {
    return "[\{line}]"
}
```

`greeter` uses it:

```pack greeter/x.pack
pack greeter @0.1.0

// Relative to the directory this file is in
depend tools_common @1.0 from path "../tools_common"
```

```x greeter/greeter.x
use tools_common
use tools_common.style as look

/// Greets people.
strand Greeter @1 {
    keep times: I64 = 0

    /// Says hello, with a running count.
    /// name: the person's name
    tool greet(name: String len 1..=20) -> String {
        set times = times + 1
        return look.box("\{tools_common.hello(name)} \{times}")
    }
}
```

A package on git is written like this, with either a tag, a branch or a commit:

```text
depend web_kit @0.3 from git "https://example.com/web_kit.git" tag "v0.3.0"
depend web_kit @0.3 from git "https://example.com/web_kit.git" branch "main"
depend web_kit @0.3 from git "https://example.com/web_kit.git" rev "3f2a…"
```

- `@1.0` is a version requirement: the same major version, and not older. When the major version is 0, the minor version must match as well.
- `x build` downloads packages from git and writes the chosen commit into `x.lock`. **Commit `x.lock` to git**, so that others compile exactly the same thing. `.x/` and `build/` are downloaded and compiled output and need not be committed.
- `x check` does not use the network. If it cannot find a package from git, run `x build` once.
- `--locked` forbids changes to `x.lock`, `--offline` stays off the network, and `--update` picks versions of git packages again.
- Two packages cannot depend on each other.
- There is no public package registry, only local directories and git addresses.

**A dependency cannot take permissions for itself.** If it needs the network or a key, your package grants it:

```text
allow net "api.example.com:443" for web_kit
allow key "model" for web_kit
```

`x.pack` can only contain the lines `pack`, `depend`, `allow net`, `allow key`, `listen` and `start`, plus `//` comments (on their own line) and `///` descriptions.

## Compile and run elsewhere

`x run` is convenient for yourself and compiles every time. To hand a program to others or put it on a server, compile it first:

```powershell
x build greeter --out build
```

Each strand becomes one `.xs` file. A strand with tools also gets a tool description, `StrandFullName.tools.json`, next to it. The other side only needs `xhost` and these files, not `x`. The same `.xs` works on both Windows and Linux.

- A `.xs` and its `.tools.json` are a pair from the same compilation. Copy them together and do not edit the `.tools.json`. If they do not match, `--call-json` refuses and asks you to run `x build` again.
- `xhost` must be the same version as the `x` that compiled the file. An older `xhost` refuses a newly compiled `.xs`.

```powershell
xhost --state data build/greeter.Greeter.xs --call-json '1.greet={"name":"Ann"}'
```

To keep it running, list all strands and end with `--serve`:

```powershell
xhost --state data --allow-net api.example.com:443 build/app.Api.xs build/app.Web.xs --keep-tool 1.refresh --serve
```

- Options that grant permissions go **before** the `.xs` files, actions go after them. Strands are numbered in the order of the `.xs` files, starting from 1.
- **Strands are paired by name.** `need clock: Clock@1` requires a strand with `give clock: Clock@1`, with the same name, interface and version. Otherwise you get `missing dependency`.
- `--state directory` stores `keep` data. Only one `xhost` at a time can use a directory. The contents are not encrypted, so do not store passwords there.
- `--versions file` records replaced versions and installed plugins, and restores them at the next start.
- `--listen 127.0.0.1:8080=0.0.0.0:80` changes the listening address without recompiling. On the public internet, put a server that handles HTTPS in front.
- Only load `.xs` files from sources you trust. They are machine code and run inside the host's process.

If it does not start, look at the exit code of `x run`. 0 is success. 1 means the source has errors, the tool failed, approval was not given, or it could not start. 2 means the command was wrong.

## Make one file

From the X source directory on Windows, build and run the sample with these commands.

```powershell
x build examples/pick --exe pick.exe
"one cat" | .\pick.exe cat
```

The package needs a `start` entry in `x.pack`. Anyone using the same operating system and processor architecture can run the file without installing X. All arguments go to the program, including `--help`.

Pass only the permissions the program needs to `x build`. They are fixed in the file. The root package gets its terminal automatically. For a program that saves state, add `--state "{data}"` to use the package's directory under the current user's data directory. Start a path with `{exe}` to refer to the program's directory. Other relative paths use the working directory at startup.

- Keys stay on the user's computer. Use `xhost key set` there first. If X is not installed, supply the matching `xhost` for this step.
- Send `pick-licenses.txt` with `pick.exe`. If there is no `licenses/` next to `x`, prepare the notices with `tools/release/licenses.sh` before distribution.
- The file is unsigned. Windows may show “Unknown publisher” the first time a downloaded program runs. You can sign the finished file with your own certificate using `signtool sign /fd SHA256 …`.
- Images are stored uncompressed and run without extraction to reduce false alarms. If antivirus software flags the program in error, submit the sample to the vendor for review.

A file made on Linux runs only on Linux:

- A downloaded file is not executable yet. Run `chmod +x FILE` first.
- Do not run `strip` on it, and do not remove its read permission. The program could no longer find what it carries and would behave as a plain `xhost`.
- The disk it is on must not be mounted with `noexec`. A read-only directory is fine.

## On two machines

A strand can use a strand on another machine with exactly the same code as a local one. Just add `remote` to the interface:

```pack library/x.pack
pack library @1.0.0
```

```x library/library.x
/// Why nothing was found.
pub choice FindErr {
    /// The query is not valid.
    bad_query(reason: String)
}

/// Looks up books.
pub interface Books @1 remote {
    /// Books whose title contains this text.
    fn find(word: String len 1..=50) -> Result[List[String], FindErr]
}

/// Runs on the machine that has the catalog.
strand Shelf @1 {
    /// Looks up books.
    give books: Books@1
    keep titles: List[String] = ["All about cats", "Raising cats", "All about dogs"]

    weave {
        provide books = self
    }

    fn find(word: String) -> Result[List[String], FindErr] {
        if word.contains("*") {
            return err(FindErr.bad_query(reason: "wildcards are not supported"))
        }
        return ok(titles.filter(|t| t.contains(word)))
    }
}

/// Runs on the other machine.
strand Reader @1 {
    need books: Books@1

    /// Looks up books.
    /// word: part of a title
    tool search(word: String len 1..=50) -> Result[List[String], FindErr] {
        return books.find(word)
    }
}
```

```x library/library_test.x
test "finds books" {
    weave Shelf
    const r = weave Reader
    expect r.search("cats") == ok(["All about cats", "Raising cats"])
    expect r.search("*") == err(FindErr.bad_query(reason: "wildcards are not supported"))
}
```

Try it on one computer first. Open two terminals, one to provide and one to use:

```powershell
xhost --rpc-loopback build/library.Shelf.xs --rpc-export 1.books=127.0.0.1:17950 --serve-ms 60000
```

```powershell
xhost --rpc-loopback --wait-ms 2000 build/library.Reader.xs --rpc-connect 1.books=127.0.0.1:17950 --call-json '1.search={"word":"cats"}'
```

`--rpc-loopback` is not encrypted and only works on the local machine. For two real machines, leave it out. Both sides then use TLS, configured for `xhost` through environment variables:

| Environment variable | Side | Contents |
|---|---|---|
| `X_RPC_TOKEN_FILE` | Both | A file with the same 32-byte random token |
| `X_RPC_P12_FILE`, `X_RPC_P12_PASSWORD` | Provider | A PKCS#12 certificate with its private key, and its password |
| `X_RPC_SERVER_NAME` | User | The domain name in the certificate |
| `X_RPC_CA_FILE` | User | When you use your own CA, its root certificate in DER format |

When writing such an interface:

- It can only contain `fn`, not `act` or `uses pay`. Range and length limits can only be on the outermost level of parameters, not on return values, record fields or list elements.
- **A lost connection means the dependency has left.** Calls in progress are cancelled, and strands that need it pause until it reconnects.
- **Nothing is retried automatically.** After a disconnect, nobody knows whether the other side acted. For calls with consequences, include an ID among the parameters so that the other side can recognize duplicates.
- Later on you can add functions at the end of the interface, and `Option` fields at the end of records. Any other change needs a new version number.
- Put the interface and the types it uses into one package that both sides depend on.

More rules are in [`spec/remote.md`](../../../spec/remote.md), and deployment is covered in [`runtime/remote`](../../../runtime/remote/README.md).

## Giving your program to others

For a command-line program built with `--exe`, send the executable and its notices. The recipient can run it without X.

- Programs you write in X are yours. You may close the source and sell them, and you do not have to mention X. This also holds for `xhost` and the standard library shipped along with your program.
- Third-party code that comes with X has its own licenses, found in `licenses/` in the archive. When you give `xhost` to others, include that directory.

The text in [LICENSE](../../../LICENSE) is authoritative.
