"""Asks language servers for hovers (and completion docs) at chosen words in
sample files, and writes their raw replies as JSON. Usage:
python3 probe.py <out.json>   (servers and positions below)."""
import json, os, shutil, subprocess, sys, threading, time, queue

HERE = os.path.dirname(os.path.abspath(__file__))
S = os.path.join(HERE, "samples")
# The language servers the bundler installs (native/language-servers, `npm ci`).
SERVERS_DIR = os.path.normpath(os.path.join(HERE, "../../../native/language-servers"))
# A Python virtual environment with numpy and scikit-learn, for sample.py's imports.
VENV = os.environ.get("PROBE_VENV", os.environ.get("VIRTUAL_ENV", ""))

def tool(name):
    """A program on PATH, by name (the probe asks only the servers it finds)."""
    return shutil.which(name) or name

SERVERS = {
    "ty": {"cmd": [tool("uvx"), "ty", "server"], "file": "sample.py", "lang": "python", "env": {"VIRTUAL_ENV": VENV}},
    "pyright": {"cmd": [tool("node"), f"{SERVERS_DIR}/node_modules/pyright/langserver.index.js", "--stdio"], "file": "sample.py", "lang": "python", "python": f"{VENV}/bin/python"},
    "typescript": {"cmd": [f"{SERVERS_DIR}/node_modules/@typescript/typescript-darwin-arm64/lib/tsc", "--lsp", "--stdio"], "file": "sample.ts", "lang": "typescript"},
    "gopls": {"cmd": [tool("gopls")], "file": "sample.go", "lang": "go"},
    "clangd": {"cmd": [tool("clangd")], "file": "sample.c", "lang": "c"},
}
# Words to hover, by file (the first occurrence after the given line's start).
TARGETS = {
    "sample.py": [("os.path.join(", "join"), ("json.dumps(", "dumps"), ("np.random.permutation(", "permutation"), ("make_moons(10", "make_moons"), ("google(1", "google"), ('rest("x"', "rest")],
    "sample.ts": [("add(x, 1)", "add"), (".map(", "map"), ("JSON.stringify", "stringify")],
    "sample.go": [("fmt.Println(", "Println"), ("Greet(\"x\")", "Greet"), ("strings.Split", "Split")],
    "sample.c": [("printf(", "printf"), ("add(1, 2)", "add"), ("strlen(", "strlen")],
}


class Client:
    def __init__(self, cmd, env, cwd):
        self.p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env={**os.environ, **env}, cwd=cwd)
        self.id = 0
        self.replies = {}
        self.q = queue.Queue()
        self.config = {}
        threading.Thread(target=self.read, daemon=True).start()

    def send(self, msg):
        body = json.dumps(msg).encode()
        self.p.stdin.write(f"Content-Length: {len(body)}\r\n\r\n".encode() + body)
        self.p.stdin.flush()

    def read(self):
        f = self.p.stdout
        while True:
            headers = {}
            while True:
                line = f.readline()
                if not line:
                    return
                line = line.decode().strip()
                if not line:
                    break
                k, v = line.split(":", 1)
                headers[k.lower()] = v.strip()
            msg = json.loads(f.read(int(headers["content-length"])))
            if "id" in msg and "method" in msg:  # server request
                result = None
                if msg["method"] == "workspace/configuration":
                    result = [self.config.get(i.get("section"), None) for i in msg["params"]["items"]]
                self.send({"jsonrpc": "2.0", "id": msg["id"], "result": result})
            elif "id" in msg:
                self.q.put(msg)

    def request(self, method, params, timeout=30):
        self.id += 1
        rid = self.id
        self.send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
        end = time.time() + timeout
        while time.time() < end:
            try:
                msg = self.q.get(timeout=end - time.time())
            except queue.Empty:
                break
            if msg.get("id") == rid:
                return msg
        return {"error": "timeout"}

    def notify(self, method, params):
        self.send({"jsonrpc": "2.0", "method": method, "params": params})


def position(text, anchor, word):
    at = text.index(anchor) + anchor.index(word) + 1
    line = text.count("\n", 0, at)
    col = at - (text.rfind("\n", 0, at) + 1)
    return {"line": line, "character": col}


def main():
    out = {}
    only = sys.argv[2:] or list(SERVERS)
    for name in only:
        spec = SERVERS[name]
        path = os.path.join(S, spec["file"])
        text = open(path).read()
        uri = "file://" + path
        c = Client(spec["cmd"], spec.get("env", {}), S)
        if "python" in spec:
            c.config["python"] = {"pythonPath": spec["python"]}
        caps = {"textDocument": {"hover": {"contentFormat": ["markdown", "plaintext"]}, "completion": {"completionItem": {"documentationFormat": ["markdown", "plaintext"], "snippetSupport": False}}, "signatureHelp": {"signatureInformation": {"documentationFormat": ["markdown", "plaintext"]}}}, "workspace": {"configuration": True}}
        init = c.request("initialize", {"processId": os.getpid(), "rootUri": "file://" + S, "workspaceFolders": [{"uri": "file://" + S, "name": "samples"}], "capabilities": caps}, timeout=60)
        c.notify("initialized", {})
        c.notify("textDocument/didOpen", {"textDocument": {"uri": uri, "languageId": spec["lang"], "version": 1, "text": text}})
        time.sleep(4)
        results = {"server_info": init.get("result", {}).get("serverInfo"), "hovers": {}}
        for anchor, word in TARGETS[spec["file"]]:
            pos = position(text, anchor, word)
            r = None
            for _ in range(6):
                r = c.request("textDocument/hover", {"textDocument": {"uri": uri}, "position": pos})
                if r.get("result"):
                    break
                time.sleep(2)
            results["hovers"][word] = r.get("result", r)
        out[name] = results
        try:
            c.request("shutdown", None, timeout=5)
            c.notify("exit", None)
        except Exception:
            pass
        c.p.kill()
        print(name, "done", file=sys.stderr)
    json.dump(out, open(sys.argv[1], "w"), indent=1)


main()
