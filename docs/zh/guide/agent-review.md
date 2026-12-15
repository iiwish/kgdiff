# 审阅 Agent 对图谱的修改

修改知识图谱的 AI Agent 可以先用 kgdiff 检查自己的改动，再拿给你看。`kgdiff mcp` 是一个走标准输入输出的 [Model Context Protocol](https://modelcontextprotocol.io/) 服务器：Claude Code、Cursor 等 MCP 客户端启动它，Agent 调用其中三个工具，比较一个图谱文件的两个版本。

`kgdiff mcp` 是**实验性**的：工具、参数和返回结果都可能在次版本里变化（见[版本策略](../versioning.md#实验性-api)）。需要 kgdiff 0.12.5 或更新的版本；`list_changes` 和以文本传入图谱需要 0.12.7，按 `kind`、`phase` 和 `node` 筛选需要 0.12.8。可通过 `tools/list` 确认服务器支持哪些参数。

## 配置

服务器就是 `kgdiff` 这个二进制，所以用哪种方式安装 kgdiff 都可以。装了 Node.js 的话，客户端启动服务器时由 `npx` 下载。

Claude Code，配置到当前项目：

```sh
claude mcp add --scope project kgdiff -- npx -y @kgdiff/cli mcp
```

这会在项目根目录写出 `.mcp.json`。用 `claude mcp get kgdiff` 检查连接。如果状态是 `Pending approval`，在项目目录启动 `claude`，核对服务器命令后再批准。其他客户端在各自的配置文件里写同样的条目，比如 Cursor 的 `.cursor/mcp.json`：

```json
{
  "mcpServers": {
    "kgdiff": {
      "command": "npx",
      "args": ["-y", "@kgdiff/cli", "mcp"]
    }
  }
}
```

已经安装了 kgdiff（`brew install iiwish/tap/kgdiff`、`npm install --global @kgdiff/cli`、`pipx install pykgdiff` 或 `cargo install kgdiff`）的话，改用 `"command": "kgdiff", "args": ["mcp"]`。没有 Node.js 时，`"command": "uvx", "args": ["--from", "pykgdiff", "kgdiff", "mcp"]` 从 PyPI 运行。

## 三个工具

**`diff_graphs`** 比较两个图谱文件，返回：

- 与 `kgdiff --markdown` 相同的 Markdown 摘要：改了什么，按变更组（hunk）归好（合并、拆分、移动、改名、增删的节点和边），重点关注的属性排在前面；
- 结构化的计数：`identical`、`hunks`（`total`、`listed`、`omitted`）、`kgdiff --json` 里的 `stats`，以及 `messages`，即命令行会打印到 stderr 的警告。

**`list_changes`** 像 `diff_graphs` 一样比较两个图谱文件，把变更组作为数据分页返回，用于 Markdown 读不完的大改动。每组变更就是 `kgdiff --json` 写在 `hunks` 里的那一项（`id`、`kind`、`phase`、`anchor`、`nodes`、`edges`、`context`、`ops`、`requires`、`summary`、`order`），另加三个字段：`title` 和 `subtitle`，即摘要里列出的那一行；`changes`，即它的 `ops` 指向的 `delta.ops` 里的操作。顺序与 `--json` 相同，也就是审阅顺序（`order` 就是下标）。

**`write_report`** 写出两个图谱文件的交互式 HTML 报告，等同 `kgdiff <before> <after> -o <output>`，返回报告的绝对路径，用在需要人来看的时候。

三个工具都接受 `before` 和 `after`（文件路径）以及主要的 diff 选项，名字、取值和默认值都和命令行的同名选项一致：`format`（`--format`）、`before_format` 和 `after_format`（`--before-format`、`--after-format`）、`match`（`--match`）、`threshold`（`--threshold`）、`hierarchy`（`--hierarchy`，列表）和 `ignore_attrs`（`--ignore-attr`，列表）。`write_report` 另有 `output`（必填）和 `title`。

`diff_graphs` 最多列出 `hunk_limit` 组变更（默认 100，与 `--markdown` 相同；0 表示全部列出），免得一次大改动占满 Agent 的上下文。超出时，Markdown 末尾会说明还有多少组没列出，`hunks.omitted` 里是这个数。要全部读到，调用 `list_changes`。

### `list_changes` 的筛选和分页

例如，只看示例中涉及 `ENTERPRISE` 的关系变更，可以用以下参数调用 `list_changes`：

```json
{
  "before": "examples/datasets/enterprise-kg/before.json",
  "after": "examples/datasets/enterprise-kg/after.json",
  "kind": "relations",
  "node": "ENTERPRISE"
}
```

三个筛选条件都可选。变更组必须**同时满足**传入的所有条件：

- `kind`：变更类型，可选 `add`、`remove`、`merge`、`split`、`modify` 或 `relations`。
- `phase`：回放阶段，可选 `remove`、`restructure`、`modify` 或 `add`。例如，移动节点的类型可以是 `modify`，阶段是 `restructure`。
- `node`：精确匹配合并图中的节点 ID（优先用变更后的 ID，否则用变更前的 ID），不匹配标签。节点可以出现在 `nodes` 或 `context` 中，因此关系变更也能通过未改动的端点查到。

服务器先筛选完整的变更组，再分页。`total`、`offset` 和 `next_offset` 按匹配结果计数，`order`、`requires` 和 `ops` 仍指向完整的 diff。翻页时保持筛选条件不变。筛选后 `total` 为 0 表示没有匹配项，不一定表示两份图谱相同。

`list_changes` 接受 `offset`（默认 0）和 `limit`（默认 50，最多 200），返回 `total`、`offset`、`next_offset`（下一页的 `offset`，最后一页之后为 `null`）、`hunks` 和 `messages`。服务器在两次调用之间不保存任何东西，每一页都重新计算 diff：输入相同，分页就相同；翻页期间文件不能改动。`offset` 超出末尾时返回空列表。

### 以文本传入图谱

`before` 或 `after` 可以换成 `before_text` 或 `after_text`，以文本传入这一侧，Agent 不必先写文件。文本就是文件的内容；因为没有文件名可以识别格式，需要在 `format` 或这一侧的 `before_format` / `after_format` 里给出 `auto` 以外的格式。每一侧只能给路径或文本之一，不能都给；一侧是文件、另一侧是文本也可以。错误信息和默认标题用参数名（`before_text`）称呼以文本传入的一侧，报告的输出文件也不能用这个名字。不会写入磁盘。一条请求最多 4 MiB，更大的图谱请用文件。

Agent 最好保留修改前的版本，例如这样交代：

> 修改 `ontology/onto.ttl` 之前，先把它复制到 `/tmp/onto-before.ttl`。改完以后，用这两个文件调用 `diff_graphs`，把摘要给我看。

## 路径和限制

- 相对路径按客户端启动服务器时的目录解析，通常是项目目录。拿不准时用绝对路径。服务器不使用客户端的 roots。
- 不接受 `-`（标准输入）：标准输入用来传协议消息。
- 输入沿用命令行的大小限制（`KGDIFF_MAX_INPUT`，默认 1 GiB，可以在服务器的 `env` 里设置），gzip 压缩的文件和 UTF-16 的处理也与命令行相同。以文本传入的图谱同样受这个限制，并且在一条请求的 4 MiB 之内。
- 服务器只读输入文件，`write_report` 另外写出输出文件；不访问网络。和 `-o` 一样，`write_report` 会覆盖 `output` 处已有的文件，但不会写到输入文件上。
- 调用失败时（文件不存在、选项取值不对、输入超过限制），返回标为错误的工具结果，内容是命令行会给出的错误信息和提示，Agent 可以据此改正调用。

## 协议

`kgdiff mcp` 实现 MCP 2026-07-28；对以 `initialize` 开始的客户端，实现 2025-11-25、2025-06-18、2025-03-26 和 2024-11-05 这几个版本。只提供工具，没有 resources、prompts、roots 和 sampling。stdout 上只有协议消息，一行一条；stderr 上只在启动时写一行。客户端关闭标准输入后退出。`kgdiff help mcp` 是本页的简要版。

## 还没有的

服务器不使用客户端提供的根目录，也不写入图谱（例如应用增量）。可以到 [issue #13](https://github.com/iiwish/kgdiff/issues/13) 讨论。
