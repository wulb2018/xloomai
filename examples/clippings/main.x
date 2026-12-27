use std.text
use std.time

/// 每条摘录有独立编号。回看后归档，内容仍然保留。
pub record Clip {
    id: I64
    body: String
    source: String
    saved: I64
    archived: Bool
}

/// 当前版本、两类摘录总数和本次筛选结果。
pub record Shelf {
    revision: I64
    active: I64
    archived: I64
    found: I64
    items: List[Clip]
}

/// 摘录簿的持久状态只在这根线中更新，不要求项目或网络权限。
strand ShelfBook @1 {
    keep clips: List[Clip] = []
    keep revision: I64 = 0

    /// 查询当前书架。新的摘录排在前面，条数表示搜索前的总数。
    /// query: 正文或出处中包含的文字
    /// archived: 选择归档或待回看
    /// page: 从零起算，每页八条
    tool browse(query: String len 0..=120, archived: Bool, page: I64 in 0..=7) -> Shelf {
        const term = query.trim().lower()
        var active: I64 = 0
        var found: I64 = 0
        var matches: List[Clip] = []
        for offset in 0..clips.len() {
            const clip = clips[clips.len() - 1 - offset]
            if not clip.archived {
                set active = active + 1
            }
            if clip.archived == archived and (
                term.is_empty()
                or clip.body.lower().contains(term)
                or clip.source.lower().contains(term)
            ) {
                if found >= page * 8 and matches.len() < 8 {
                    matches.push(clip)
                }
                set found = found + 1
            }
        }
        return Shelf {
            revision: revision,
            active: active,
            archived: clips.len() - active,
            found: found,
            items: matches,
        }
    }

    fn check_version(expected: I64) -> Result[Unit, String] {
        if expected != revision {
            return err("书架已有变化，请刷新后核对。")
        }
        if revision >= 9007199254740991 {
            return err("版本编号已用完。")
        }
        return ok(())
    }

    /// 保存一条摘录。空内容、重复内容和过期提交不会占用编号。
    /// body: 摘录正文
    /// source: 书名或出处，可以留空
    /// expected: 上一次查询看到的版本号
    tool collect(body: String, source: String, expected: I64) -> Result[I64, String] {
        check_version(expected)?
        const content = text.replace(s: body.trim(), old: "\r\n", new: "\n")
        const origin = source.trim()
        if content.is_empty() or content.bytes().len() > 2048 or origin.bytes().len() > 256 {
            return err("请填写正文。正文最多 2048 字节，出处最多 256 字节。")
        }
        for clip in clips {
            if clip.body == content and clip.source == origin {
                if clip.archived {
                    return err("已在归档里，可从归档恢复。")
                }
                return err("这条摘录已保存。")
            }
        }
        if clips.len() >= 64 {
            return err("本册最多保存 64 条摘录，归档也计入总数。")
        }
        const id = clips.len() + 1
        clips.push(copy(Clip {
            id: id,
            body: content,
            source: origin,
            saved: time.unix_ms(time.now()),
            archived: false,
        }))
        set revision = revision + 1
        return ok(id)
    }

    /// 将条目移入归档或恢复到待回看。
    /// id: 摘录编号
    /// archived: 归档为 true，恢复为 false
    /// expected: 上一次查询看到的版本号
    tool move_clip(id: I64, archived: Bool, expected: I64) -> Result[I64, String] {
        check_version(expected)?
        if id < 1 or id > clips.len() {
            return err("这条摘录不存在。")
        }
        const row = clips[id - 1]
        if row.archived != archived {
            set clips[id - 1] = copy(Clip {
                id: id,
                body: row.body,
                source: row.source,
                saved: row.saved,
                archived: archived,
            })
            set revision = revision + 1
        }
        return ok(revision)
    }
}
