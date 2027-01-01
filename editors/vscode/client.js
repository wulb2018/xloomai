// 语言服务器的客户端：启动 `x lsp`，在标准输入输出上收发 JSON-RPC。不依赖任何 npm 包。
'use strict';

const { spawn } = require('child_process');

class Client {
    /**
     * @param {string} command `x` 程序
     * @param {{ log(text: string): void, trace(): boolean, onNotify(method: string, params: any): void, onExit(error: Error | null): void }} host
     */
    constructor(command, host) {
        this.host = host;
        this.next = 1;
        this.waiting = new Map();
        this.buf = Buffer.alloc(0);
        this.closed = false;
        this.stopping = false;
        this.proc = spawn(command, ['lsp', '--stdio'], { windowsHide: true });
        this.proc.on('error', (e) => this.close(e));
        // 'close' 在输出都读完以后才来，最后的错误信息不会丢。
        this.proc.on('close', (code, signal) => {
            this.close(this.stopping ? null : new Error(`the language server stopped (${signal || `exit code ${code}`})`));
        });
        this.proc.stdin.on('error', () => {});
        this.proc.stdout.on('data', (d) => this.read(d));
        this.proc.stderr.on('data', (d) => host.log(d.toString('utf8').trimEnd()));
    }

    close(error) {
        if (this.closed) return;
        this.closed = true;
        for (const w of this.waiting.values()) w.resolve(null);
        this.waiting.clear();
        this.host.onExit(error);
    }

    read(data) {
        this.buf = this.buf.length ? Buffer.concat([this.buf, data]) : data;
        for (;;) {
            const head = this.buf.indexOf('\r\n\r\n');
            if (head < 0) return;
            const m = /content-length:\s*(\d+)/i.exec(this.buf.toString('ascii', 0, head));
            if (!m) {
                this.host.log('a message from the language server has no length; stopped');
                this.proc.kill();
                return;
            }
            const end = head + 4 + Number(m[1]);
            if (this.buf.length < end) return;
            const body = this.buf.toString('utf8', head + 4, end);
            this.buf = this.buf.subarray(end);
            if (this.host.trace()) this.host.log(`← ${body}`);
            this.handle(JSON.parse(body));
        }
    }

    handle(msg) {
        if (msg.method !== undefined) {
            if (msg.id === undefined) this.host.onNotify(msg.method, msg.params);
            else this.send({ id: msg.id, error: { code: -32601, message: `${msg.method} is not supported` } });
            return;
        }
        const w = this.waiting.get(msg.id);
        if (!w) return;
        this.waiting.delete(msg.id);
        if (msg.error) {
            this.host.log(`${w.method}：${msg.error.message}`);
            w.resolve(null);
        } else {
            w.resolve(msg.result);
        }
    }

    send(msg) {
        if (this.closed) return;
        const body = JSON.stringify({ jsonrpc: '2.0', ...msg });
        if (this.host.trace()) this.host.log(`→ ${body}`);
        this.proc.stdin.write(`Content-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`);
    }

    notify(method, params) {
        this.send({ method, params });
    }

    /** 出错、服务器退出时得到 null。 */
    request(method, params) {
        if (this.closed) return Promise.resolve(null);
        const id = this.next++;
        return new Promise((resolve) => {
            this.waiting.set(id, { method, resolve });
            this.send({ id, method, params });
        });
    }

    async stop() {
        if (this.closed) return;
        this.stopping = true;
        const timer = setTimeout(() => this.proc.kill(), 2000);
        const done = new Promise((r) => this.proc.once('close', r));
        await this.request('shutdown');
        this.notify('exit');
        await done;
        clearTimeout(timer);
    }
}

module.exports = { Client };
