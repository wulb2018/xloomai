# 6. Side effects

Some actions only affect the strand itself. Others affect the outside world. X sorts the second kind into three classes, and every call must say which one it is:

| Class | Examples | Written as | If something goes wrong |
|---|---|---|---|
| Can be undone | Adding a layer, changing a setting | `do` | Undone automatically |
| Cannot be taken back | Sending mail, placing an order, sending a request | `fire ... compensate ...` | The remedy runs |
| Costs money | Calling a model | `pay ... within ...` | Stops when over budget |

Search the code for these three words and you find every place that has consequences.

## Undoable: `act` and `do`

```x
/// A canvas, using text in place of real layers.
strand Canvas @1 {
    var layers: List[String] = []

    /// Adds a layer and returns its position.
    act add_layer(name: String) -> I64 {
        forward {
            layers.push(copy(name))
            return layers.len() - 1
        }
        backward(index) {
            layers.remove(index)
        }
    }

    /// Adds several layers. If any name is empty, none are added.
    /// names: the layer names
    tool add_all(names: List[String]) -> Bool {
        trial {
            for name in names {
                require not name.is_empty()
                do add_layer(name)
            }
        } otherwise {
            return false
        }
        return true
    }

    /// How many layers there are.
    tool count() -> I64 {
        return layers.len()
    }
}
```

- An `act` states both how to do something (`forward`) and how to undo it (`backward`). Whatever `forward` returns is handed to `backward`.
- **`trial` means "try this".** If a `require` condition does not hold, every `do` inside is undone, the data of the strands involved is restored, and `otherwise` runs. A `?` that meets an error inside also undoes everything, then passes the error to the caller. Leaving with `return` counts as success and keeps what was done.
- When a strand is taken out or breaks, everything it did with `do` is also undone, in reverse order.
- Interfaces and `act` can be marked `commutes`, meaning that several uses can be undone in any order with the same result. Adding and subtracting amounts qualifies. "Remember the old value and write it back" does not. `x test` checks the claim ([chapter 8](08-testing.md)).
- **Only one strand at a time can use an `act` that is not marked `commutes`.** If two strands need it, startup reports X0821. To share it, make it independent of order and add `commutes`.

Ordinary functions have no `backward`. To make a single call undoable, add `undo`:

```x
/// The sign at the door.
strand Sign @1 {
    fn show(line: String) {
        log(line)
    }

    weave {
        do show("Open") undo show("Closed")
    }
}
```

This strand shows "Open" when it starts and "Closed" when it is taken out.

## Irreversible: `fire`

```x
/// A mail service.
interface Mail @1 {
    /// Sends a message and returns its number.
    fn send(to: String, body: String) -> Result[U64, MailErr] uses fire
    /// Sends another one saying the first was a mistake.
    fn apologize(id: U64) uses fire
}

/// The message could not be sent.
pub choice MailErr {
    refused
}

/// Notifies customers.
strand Notice @1 {
    need mail: Mail@1

    /// Notifies a customer and returns the message number.
    /// who: the recipient
    tool notify(who: String) -> Result[U64, MailErr] uses fire {
        const id = fire mail.send(to: who, body: "Your order has shipped")?
            compensate mail.apologize(it)
        return ok(id)
    }
}
```

- `compensate` states the remedy. If the mail went out but a later step fails, another message explains. `it` is the result of the send. If there is no remedy, write `compensate none` to show you have thought about it.
- To use the result, write `const name = fire ...`. `fire` cannot appear inside another expression.
- A function that does this must say `uses fire` in its signature. Callers see from the signature that it has consequences, and must write `fire` too.

### Only once everything else is done: `after quiet`

Notifications are best sent after the work at hand has succeeded. With `after quiet`, the action is noted down first and runs only when the strand is idle and no other call is in progress:

```x
/// Somewhere to send notifications.
interface Bell @1 {
    /// Rings once.
    fn ring(line: String) uses fire
}

/// A small shop.
strand Shop @1 {
    need bell: Bell@1
    keep stock: I64 = 3

    /// Sells one item and returns how many are left.
    tool sell() -> I64 uses fire {
        fire bell.ring("Sold one")
            compensate none
            after quiet
        set stock = stock - 1
        return stock
    }
}
```

`sell` returns first and the bell rings afterwards. If the strand breaks or the call is cancelled, the bell does not ring. Returning `err` counts as a normal end and the bell still rings, so check for failure before you write `fire`. Because the action has not happened yet, you cannot use its result.

## Costing money: `pay`

```x
/// A model that answers questions.
interface Model @1 {
    /// Answers a question.
    fn ask(q: String) -> Result[String, ModelErr] uses pay
}

/// No answer.
pub choice ModelErr {
    busy
}

/// Summarizes articles.
strand Summary @1 {
    need model: Model@1

    /// Summarizes in one sentence.
    /// body: the article
    tool summarize(body: String) -> Result[String, ModelErr | OverBudget] uses pay {
        return pay model.ask("Summarize in one sentence: \{body}") within 2000tok, 8s
    }
}
```

`within 2000tok, 8s` is the budget: at most 2000 tokens and at most 8 seconds. You can give just one of them. Going over yields `err(OverBudget)`, which is why it appears in the return type. To tell the user something friendlier, write `err(OverBudget) => "That took too long, please try again"` in a `match`.

An action that costs money and cannot be taken back uses both, in the order `fire pay ... within ... compensate ...`:

```x
/// A drawing service that charges per picture.
interface Painter @1 {
    /// Draws a picture and returns its address.
    fn paint(what: String) -> Result[String, String] uses pay, fire
}

/// Draws pictures.
strand Studio @1 {
    need painter: Painter@1

    /// Draws a picture, waiting at most a minute.
    /// what: what to draw
    tool draw(what: String) -> Result[String, String | OverBudget] uses pay, fire {
        const url = fire pay painter.paint(what) within 1min
            compensate none
        return url
    }
}
```

**`pay` is also how you put a time limit on other waits.** It only works on functions marked `uses pay`, so wrap the call first:

```x
/// A slow service.
interface Slow @1 {
    /// Asks something.
    fn ask(q: String) -> String
}

/// Does not wait forever.
strand Impatient @1 {
    need slow: Slow@1

    fn ask_limited(q: String) -> String uses pay {
        return slow.ask(q)
    }

    /// Waits at most three seconds.
    tool ask(q: String) -> String uses pay {
        return match pay ask_limited(q) within 3s {
            ok(answer) => answer
            err(OverBudget) => "No answer in time"
        }
    }
}
```

## Look before you commit: `Preview`

Some tools make big changes that a person should see first. A tool that returns `Preview` works in two steps. `draft` computes a result to show, and `apply` runs only after approval.

```x
/// Where articles are stored.
interface Pages @1 {
    /// Reads the full text.
    fn load(name: String) -> String
    /// Replaces the full text.
    fn save(name: String, body: String) uses fire
}

/// Edits articles.
strand Editor @1 {
    need pages: Pages@1

    /// Replaces a word throughout an article. Shows the result first.
    /// name: which article
    /// old: the word to replace
    /// new: what to put instead
    tool replace_word(name: String, old: String, new: String) -> Preview[String] uses fire {
        draft {
            return swap(body: pages.load(name), old: old, new: new)
        }
        apply(result) {
            fire pages.save(name: name, body: result)
                compensate none
        }
    }
}

fn swap(body: String, old: String, new: String) -> String {
    var out = ""
    var first = true
    for part in body.split(old) {
        if first {
            set out = part
            set first = false
        } else {
            set out = "\{out}\{new}\{part}"
        }
    }
    return out
}
```

`draft` may not have side effects, and the compiler checks this. Nothing changes until a person agrees.

## Where these are not allowed

| Place | Not allowed |
|---|---|
| Inside `weave`, `during`, `act` | `fire`, `pay` |
| Inside `draft` | `do`, `fire`, `pay` |
| Inside `|x| ...`, initial values of fields and constants, `migrate` | None of them, and no waiting |

`weave` and `during` are excluded because a strand may start many times as its dependencies come and go. Mail sent on startup would go out again and again. Put such actions in a tool.
