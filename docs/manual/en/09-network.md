# 9. Networking and models

## Packages and permissions

To use the network, a program must be a package whose `x.pack` says where it may connect. Anything not listed is unreachable, so one look at `x.pack` tells you whom an application talks to.

```text
pack my_app @0.1.0
allow net "api.example.com:443"
allow key "model"
```

| Line | Meaning |
|---|---|
| `allow net "host:port"` | An address it may connect to. `"*.example.com"` covers all subdomains, `"*"` covers any address |
| `allow key "name"` | A key it may use. The host keeps the contents |
| `listen "address" to Strand.key` | Connects a port to this strand, to serve web pages |
| `depend name @version from path "directory"` | Uses another package, see [chapter 13](13-packages.md) |

These lines are only requests, and by default everything is refused. You grant them when running the program, with options placed before the strands: `xhost --allow-net api.example.com:443 build/strand.xs`.

## Sending a request and reading JSON

```pack rate/x.pack
pack rate @0.1.0
allow net "api.example.com:443"
```

```x rate/rate.x
use std.json
use std.net

/// What the service returns.
record Reply {
    usd: F64
    updated: Option[String]
}

/// Why there is no rate.
pub choice RateErr {
    /// The service reported an error.
    status(code: U16)
}

/// Looks up exchange rates.
strand Rate @1 {
    need http: net.Http@1

    /// How much one euro is worth in US dollars.
    tool usd() -> Result[F64, net.NetErr | RateErr | json.JsonErr] {
        const r = http.get("https://api.example.com/rate")?
        if not r.is_ok() {
            return err(RateErr.status(code: r.status))
        }
        const reply = json.decode[Reply](r.text())?
        return ok(reply.usd)
    }
}
```

- `need http: net.Http@1` is the network, provided by the host.
- `http.get` can fail in many ways: no connection, a timeout, no permission. A 404 from the site is not a failure, so check `r.status` yourself.
- `json.decode[Reply]` turns text into a `Reply`. Missing fields and wrong types give an error that says where. Use `Option` for fields that may be absent.
- Requests that change something outside use `fire http.send(...)`.
- The default time limit is 30 seconds. Change it with `set req.timeout = 2min`. A reply may be at most 16 MiB.
- Non-English characters, spaces and `&` in an address must be escaped with `std.encode`:

```x
use std.encode

fn search_url(word: String) -> String {
    return "https://api.example.com/search?q=\{encode.percent(word)}"
}
```

The host can withdraw network permission while the program runs. New requests then get `denied`, and requests in progress may get `closed`. If you get `closed` after something like placing an order, first check whether the other side received it. Simply sending it again may order twice.

## Calling a language model

Never put a key in your code. Store it from the terminal first. What you type is not shown:

```powershell
xhost key set model --to api.anthropic.com
```

The program only names the key, and the host fills it in when sending. Ordinary X strands cannot read the key itself. A program you have granted it to can still use it for requests to the given service, which may cost money.

On Windows, keys are stored in the system's Credential Manager. On Linux and WSL, the default group is in `~/.xloom/keys` and other groups are in `~/.xloom/groups/<group>/keys`. These files are plain text, protected by your user account and file permissions: 0700 for new directories and 0600 for files. This version does not read keys from the old configuration directory, and does not move or delete the old files. After upgrading, store the keys you need again with the command above.

```pack ask/x.pack
pack ask @0.1.0
allow net "api.anthropic.com:443"
allow key "model"
```

```x ask/ask.x
use std.json
use std.net
use std.text

record Message {
    role: String
    content: String
}

record Ask {
    model: String
    max_tokens: I64
    messages: List[Message]
}

record Block {
    type: String
    text: Option[String]
}

record Reply {
    content: List[Block]
}

/// Why there is no answer.
pub choice AskErr {
    /// The service reported an error.
    service(code: U16, body: String)
}

/// Asks a language model.
strand Asker @1 {
    need http: net.Http@1

    /// Asks a question and returns the answer.
    /// question: the question
    tool ask(
        question: String len 1..=4000,
    ) -> Result[String, net.NetErr | AskErr | json.JsonErr] uses fire {
        const body = json.encode(Ask {
            model: "claude-opus-5-6",
            max_tokens: 16000,
            messages: [Message { role: "user", content: question }],
        })
        var req = net.Request.post(
            url: "https://api.anthropic.com/v1/messages",
            body: body,
            content_type: "application/json",
        )
        set req.timeout = 10min
        set req = req.with_header(name: "anthropic-version", value: "2026-10-21")
        set req = req.with_key(header: "x-api-key", key: "model")
        const r = fire http.send(req)?
            compensate none
        if not r.is_ok() {
            return err(AskErr.service(code: r.status, body: r.text()))
        }
        return ok(answer(json.decode[Reply](r.text())?))
    }
}

/// Joins the text parts of the answer.
fn answer(reply: Reply) -> String {
    const parts = reply.content.filter(|b| b.type == "text").map(|b| b.text.unwrap_or(""))
    return text.join(parts: parts, sep: "")
}
```

Run it:

```powershell
x run ask ask question="Introduce yourself in one sentence" --allow-net api.anthropic.com:443 --allow-key ask.Asker=model
```

The first `ask` is the directory, the second is the tool. If you forget to grant something, `x run` lists the options you still need.

Many services use the OpenAI-compatible format instead. The key goes into `authorization`, using `req.with_bearer("model")`, and the address and JSON look different. The [networking chapter of the skill](../../../skills/x-lang/references/network.md) has complete code for both formats.

## Showing an answer as it arrives

A model may take ten seconds or more to finish a paragraph. `net.Http` returns only after the entire reply has arrived, so the interface just waits. To show text as it comes in, use `net.Live`:

```pack talk/x.pack
pack talk @0.1.0
allow net "example.com:443"
```

```x talk/talk.x
use std.net

/// Receives text that arrives gradually.
strand Talk @1 {
    need live: net.Live@1

    var said: String = ""

    /// Starts receiving and returns when everything has arrived.
    tool start() -> Result[Bool, net.NetErr] {
        set said = copy("")
        resource s = live.open(net.Request.get("https://example.com/story"))?
        var reader = net.EventReader.new()
        while true {
            const part = live.next(s.id)? else {
                break
            }
            for e in reader.feed(part) {
                set said = copy("\{said}\{e.data}")
            }
        }
        const success = s.is_ok()
        live.close(s.id)
        return ok(success)
    }

    /// What has arrived so far.
    tool partial() -> String {
        return said
    }
}
```

```x talk/talk_test.x
use std.testing

test "arrives piece by piece" {
    const web = weave testing.FakeLive
    web.answer(part: "story", chunks: ["data: Once upon\n\n", "data:  a time\n\n"])
    const talk = weave Talk
    expect talk.start() == ok(true)
    expect talk.partial() == "Once upon a time"
}
```

- `live.open` returns as soon as the status code arrives, before the body. `live.next` waits for the next piece and returns `none` when there is no more.
- The strand is free while it waits, so `partial` can be called. If the interface asks every 200 milliseconds, the text appears to flow.
- Most model services use a format called SSE: a line with `data:` and the content, and an empty line to end each event. `net.EventReader` takes it apart, even when a character is split across two pieces.
- For POST, use `fire live.open_send(req)`. Like `http.send`, it needs `compensate`.
- `resource s` lets the compiler keep track of the connection. `s.id` can only be passed directly to the same `live.next` and `live.close`. To look at the status after closing, take out `success` first, as above.
- The built-in host reclaims the connection when the call that opened it ends. Leaving the braces of an `if` or a loop does not close it early. To release it sooner, write `live.close(s.id)`, and do not use `s` afterwards.

Complete code for real model services, in both formats, is in section 4 of the skill's [networking chapter](../../../skills/x-lang/references/network.md).

## When the other side speaks first: WebSocket

With market data or chat rooms, messages can arrive at any time once you are connected. Use `net.Socket`:

```pack prices/x.pack
pack prices @0.1.0
allow net "feed.example.com:443"
```

```x prices/prices.x
use std.net

/// Market prices.
strand Prices @1 {
    need feed: net.Socket@1
    var last: String = ""

    /// Keeps receiving until the other side closes. Started by the host.
    tool follow() -> Result[Unit, net.NetErr] uses fire {
        resource id = fire feed.connect(net.Request.get("wss://feed.example.com/prices"))?
            compensate none
        fire feed.send(id: id, message: net.Message.text(body: "all"))?
            compensate none
        while true {
            const got = feed.next(id)? else {
                break
            }
            match got {
                text(body) => {
                    set last = copy(body)
                }
                bytes(_) => {}
            }
        }
        feed.close(id)
        return ok(())
    }

    /// The latest message.
    tool latest() -> String {
        return last
    }
}
```

`next` waits for the next message and returns `none` when the other side has closed. So put it in a long-running tool: `x run prices --keep-tool follow --allow-net feed.example.com:443`.

In the test, write a fake that delivers two messages and then closes:

```x prices/prices_test.x
use std.net

/// A fake connection.
strand FakeFeed @1 {
    /// The connection.
    give feed: net.Socket@1
    var given: I64 = 0
    var sent: List[net.Message] = []

    weave {
        provide feed = self
    }

    fn connect(req: net.Request) -> Result[net.SocketId, net.NetErr] uses fire {
        return ok(net.SocketId(1))
    }

    fn next(id: net.SocketId) -> Result[Option[net.Message], net.NetErr] {
        set given = given + 1
        if given > 2 {
            return ok(none)
        }
        return ok(some(net.Message.text(body: "message \{given}")))
    }

    fn send(id: net.SocketId, message: net.Message) -> Result[Unit, net.NetErr] uses fire {
        sent.push(copy(message))
        return ok(())
    }

    fn close(id: net.SocketId) {}

    /// What it received.
    tool received() -> List[net.Message] {
        return sent
    }
}

test "the other side closes after two messages" {
    const web = weave FakeFeed
    const p = weave Prices
    fire p.follow()?
        compensate none
    expect p.latest() == "message 2"
    expect web.received() == [net.Message.text(body: "all")]
}
```

## Serving web pages

```pack site/x.pack
pack site @0.1.0
listen "127.0.0.1:8080" to Web.page
```

```x site/web.x
use std.net

/// A small website.
strand Web @1 {
    /// The pages.
    give page: net.Handler@1
    keep visits: I64 = 0

    weave {
        provide page = self
    }

    fn handle(req: net.Request) -> net.Response {
        if req.path() != "/" {
            return net.Response.empty(404)
        }
        set visits = visits + 1
        return net.Response.of_json("{\"visits\": \{visits}}")
    }
}
```

```powershell
x run site
```

`127.0.0.1` means that only this computer can reach it. `handle` is called once for each request.
