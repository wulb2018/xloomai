use pulse
use std.json
use std.net
use std.text

/// 上传一次可重放的初始状态与输入。
pub record Session {
    world: pulse.World
    inputs: List[pulse.Input]
}

/// 独立模拟服务。包不声明对外监听，部署者决定是否接入。
strand Simulation @1 {
    /// 仅接受 POST /simulate，不请求外部地址。
    give web: net.Handler@1

    weave {
        provide web = self
    }

    fn handle(req: net.Request) -> net.Response {
        if req.path() != "/simulate" {
            return net.Response.empty(404)
        }
        if req.method != net.Method.post {
            return net.Response.empty(405)
        }
        if req.body.len() > 131072 {
            return net.Response.empty(413)
        }
        const source = text.decode(req.body) else {
            return net.Response.empty(400)
        }
        const session = json.decode_strict[Session](source) else {
            return net.Response.empty(400)
        }
        const next = pulse.replay(current: session.world, inputs: session.inputs) else {
            return net.Response.empty(422)
        }
        return net.Response.of_json(json.encode(next))
    }

    /// 无网络的本地调用与 HTTP 入口共享状态验证和输入推进。
    tool simulate(session: Session) -> Result[pulse.World, pulse.Problem] {
        return pulse.replay(current: session.world, inputs: session.inputs)
    }
}
