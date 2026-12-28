use std.json

/// 可信宿主核验厂商、接口和模型策略后的单次变更，不包含密钥。
pub choice Change {
    choose(
        voice: Bool,
        provider: String,
        model: String,
        pause: I64,
        custom: Option[Custom],
        effort: Option[String],
        limits: Option[Limits],
    )
    remove(voice: Bool, provider: String, model: String)
    forget(provider: String)
    rebuild
}

/// 宿主在持有写锁时使用的发布内容，不交给网页。
pub record Prepared {
    content: String
    backup: Bool
    restart: Bool
}

fn (slot: Selection) without(provider: String, model: String) -> Selection {
    var changed = slot
    const names = slot.profiles.get(provider).unwrap_or([]).filter(|name| name != model)
    if model.is_empty() or names.is_empty() {
        changed.profiles.remove(provider)
        if changed.selected == provider {
            set changed.selected = ""
        }
    } else {
        changed.profiles.insert(key: provider, value: names)
    }
    return changed
}

fn (slot: Selection) prefer(provider: String, model: String) -> Selection {
    var changed = slot
    set changed.selected = provider
    if not provider.is_empty() {
        var names = [model]
        for item in slot.profiles.get(provider).unwrap_or([]) {
            if item != model {
                names.push(item)
            }
        }
        changed.profiles.insert(key: provider, value: names)
    }
    return changed
}

// 同时约束手工编辑的文件和经编辑器回放的变更。与 xide 的请求策略一致。
fn valid_limits(provider: String, model: String, limits: Limits) -> Bool {
    const flash = provider == "siliconflow" and model == "deepseek-ai/DeepSeek-V4.1-Flash"
    if limits.context < 1024 or limits.context > 10000000 or limits.output < 1 or limits.output > 1048576 {
        return false
    }
    if flash {
        if limits.context > 1048576 or limits.thinking < 128 or limits.thinking > 32768 {
            return false
        }
    } else if limits.thinking != 0 {
        return false
    }
    return limits.output + limits.thinking < limits.context
}

fn revise(before: Settings, change: Change) -> Option[Settings] {
    var next = before
    var chat = Selection { selected: before.selected, profiles: before.profiles }
    match change {
        choose(voice, provider, model, pause, custom, effort, limits) => {
            const name = model.trim()
            if not provider.is_empty() and (name.is_empty() or name.len() > 256) {
                return none
            }
            match limits {
                some(value) => {
                    if voice or provider.is_empty() or not valid_limits(
                        provider: provider,
                        model: name,
                        limits: value,
                    ) {
                        return none
                    }
                    var entries = next.limits.get(provider).unwrap_or(Map.new())
                    entries.insert(key: name, value: value)
                    next.limits.insert(key: provider, value: entries)
                }
                none => {}
            }
            match custom {
                some(vendor) => {
                    if vendor.id != provider or before.custom.any(|v| v.id == provider) {
                        return none
                    }
                    next.custom.push(vendor)
                }
                none => {}
            }
            if voice {
                if not [0, 3, 5, 8].contains(pause) or effort.is_some() {
                    return none
                }
                set next.pause = pause
                set next.voice = before.voice.prefer(provider: provider, model: name)
            } else {
                set chat = chat.prefer(provider: provider, model: name)
                match effort {
                    some(value) => {
                        if provider.is_empty() or not [
                            "",
                            "low",
                            "medium",
                            "high",
                            "xhigh",
                            "max",
                        ].contains(value) {
                            return none
                        }
                        next.efforts.insert(key: provider, value: value)
                    }
                    none => {}
                }
            }
        }
        remove(voice, provider, model) => {
            if provider.is_empty() or model.is_empty() {
                return none
            }
            if voice {
                set next.voice = before.voice.without(provider: provider, model: model)
            } else {
                set chat = chat.without(provider: provider, model: model)
                var entries = next.limits.get(provider).unwrap_or(Map.new())
                entries.remove(model)
                if entries.is_empty() {
                    next.limits.remove(provider)
                } else {
                    next.limits.insert(key: provider, value: entries)
                }
            }
        }
        forget(provider) => {
            if provider.is_empty() {
                return none
            }
            set chat = chat.without(provider: provider, model: "")
            set next.voice = before.voice.without(provider: provider, model: "")
            set next.custom = before.custom.filter(|v| v.id != provider)
            next.efforts.remove(provider)
            next.limits.remove(provider)
        }
        rebuild => {
            return none
        }
    }
    set next.selected = chat.selected
    set next.profiles = chat.profiles
    return some(next)
}

fn prepare_change(raw: Option[Bytes], change: Change) -> Result[Prepared, Problem] {
    var before = blank()
    match raw {
        some(data) => {
            const settings = decode(data) else {
                if change == Change.rebuild {
                    return ok(
                        Prepared { content: json.encode(blank()), backup: true, restart: true },
                    )
                }
                return err(Problem.damaged)
            }
            set before = settings
        }
        none => {}
    }
    const next = revise(before: before, change: change) else {
        return err(Problem.invalid)
    }
    const content = json.encode(next)
    if content.bytes().len() > 1048576 {
        return err(Problem.large)
    }
    if decode(content.bytes()) != some(next) {
        return err(Problem.invalid)
    }
    const restart = before.selected != next.selected or before.profiles != next.profiles or before.efforts != next.efforts or before.limits != next.limits
    return ok(Prepared { content: content, backup: false, restart: restart })
}
