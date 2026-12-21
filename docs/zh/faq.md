# 常见问题

## kgdiff 会上传我的数据吗？

不会。命令行在你的机器上运行，Playground 和查看器在你的浏览器里计算。kgdiff 也不会联网获取任何内容：远程的 JSON-LD context 会被拒绝，RDF/XML 里的外部实体从不加载。报告是可以离线使用的单个文件。

## 图最大可以多大？

diff 引擎能处理几十万个节点的图：在 id 完全一致的情况下，10 万个节点、30 万条关系的预算是 2 秒以内。内存占用随图的大小和变化的多少增长，图在百万三元组左右时会用到数 GB，JSON 和 HTML 输出的峰值可能接近。图非常大时，`--stat` 和 `--markdown` 最省资源，查看器打开时会开启“仅看变更”。各项目标见 [Architecture：budgets](../architecture.md#budgets)（英文）。

### 本地运行一次要多久？

以下数据来自 Apple M5、32 GiB、macOS 27.0.1，使用 kgdiff 0.12.8 的 release 构建和默认 `--match auto`。每格为三次独立运行的耗时（秒）和峰值 RSS（MiB）各自的中位数。计时包括读取、解析、比较和输出，不包括在浏览器中打开报告。文件缓存未清空，结果会随机器负载而变化。

| 数据     | 节点            | 关系              | `--stat`     | `--json -`    | HTML          | HTML 字节数 |
| -------- | --------------- | ----------------- | ------------ | ------------- | ------------- | ----------- |
| HP       | 20,482 → 20,606 | 24,436 → 24,546   | 0.84 / 222.8 | 0.97 / 263.2  | 1.22 / 280.0  | 3,678,133   |
| MONDO    | 64,817 → 64,851 | 135,891 → 135,535 | 3.04 / 885.3 | 4.29 / 1057.8 | 6.92 / 1050.2 | 8,830,239   |
| LLM JSON | 9,750 → 10,000  | 13,750 → 14,750   | 0.98 / 123.7 | 0.79 / 192.0  | 1.94 / 202.5  | 2,485,223   |

- HP · [2026-09-01](https://github.com/obophenotype/human-phenotype-ontology/releases/download/v2026-09-01/hp.obo) → [2026-12-09](https://github.com/obophenotype/human-phenotype-ontology/releases/download/v2026-12-09/hp.obo)
- MONDO · [2026-11-03](https://github.com/monarch-initiative/mondo/releases/download/v2026-11-03/mondo.obo) → [2026-12-01](https://github.com/monarch-initiative/mondo/releases/download/v2026-12-01/mondo.obo)
- LLM JSON 为合成数据。分别复制 `examples/datasets/llm-extraction` 的前后两张图各 250 次，按副本编号（`0:` 到 `249:`）给节点 id、标签和关系两端的 id 加前缀，合并节点和关系数组，省略 meta。

两个本体均使用相邻发布版。MONDO 两版都提示 `GO:0051705` 有多个名称，测试保留原文件。将文件放在下列目录，设置 `before` 和 `after` 为对应文件名。macOS 的 `maximum resident set size` 以字节为单位。

```sh
cargo build --release -p kgdiff
bin="$PWD/target/release/kgdiff"
cd /tmp/kgdiff-bench
/usr/bin/time -l "$bin" "$before" "$after" --stat >result
/usr/bin/time -l "$bin" "$before" "$after" --json - >result
/usr/bin/time -l "$bin" "$before" "$after" -o /tmp/kgdiff-bench/report.html >result
wc -c report.html
```

## 为什么一个变化被报告成合并或迁移，而不是删除加新增？

因为 kgdiff 跨版本匹配了节点，并判断了它们经历了什么。如果它把你认为不同的节点配成了一对，可以用 `--match id` 只按 id 配对，调高 `--threshold`，或者用 `--no-merges` 和 `--no-splits` 关闭合并和拆分检测。

## 为什么 kgdiff 没有把我认为相同的两个节点配成一对？

它们的相似度低于阈值（默认 0.82），或者另有一个候选的可能性差不多。这类差一点配上的候选会作为“可能的匹配”列出：在终端摘要和 Markdown 摘要（因此也包括 PR 评论）的最后，以及查看器的详情面板里。可以调低 `--threshold`，把旧名称补充为别名，或者用替代声明明确指出配对关系（OBO 用 `replaced_by`，RDF 用 `IAO:0100001`，kgdiff JSON 用 `replacedBy`）。[kgdiff 如何区分各种变化](./guide/matching.md)用例子逐一说明，评分方式见[没有稳定 id 的图](./guide/llm-graphs.md)。

## 输出是确定的吗？

是的。输入和选项相同，diff、增量和布局就逐字节相同。HTML 报告默认包含时间戳，加上 `--reproducible` 就不会写入。

## kgdiff 能比较 OWL 公理吗？

kgdiff 比较的是本体所描述的图，存在量词约束也包括在内，但它不做推理，其他类表达式会显示为匿名节点。要在公理层面审阅，请同时使用 `robot diff` 这类工具。参见[本体](./guide/ontologies.md#局限)。

## 怎样忽略总在变的属性？

用 `--ignore-attr <key>`，每个键重复一次。被忽略的属性仍会在详情里显示，但不会算作变化。增量仍然带上它们，所以应用增量得到的正好是新版本（见[增量格式](delta-format.md#被忽略的属性)）。

## kgdiff 支持哪些语言？

英文和中文：命令行和报告用 `--locale zh-CN`，查看器用 `locale` 属性。默认情况下，命令行跟随 `LANG`，查看器跟随浏览器的语言。

## kgdiff 和其他工具有什么不同？

文本 diff 比较的是序列化结果；ROBOT diff 这类本体工具以文本形式列出变化的公理。kgdiff 会匹配节点、说出变化的名称（合并、拆分、迁移、改名），并把两个版本画在同一张稳定的地图上供审阅。[首页的对比](/?lang=zh#compare)有更详细的说明。

## kgdiff 能只看一张图吗？

不能。kgdiff 总是比较两个版本，它的颜色表示变化，单独一张图画出来会是一整片灰色。要浏览一张图，请使用图可视化库：[用 G6 浏览单张图](./guide/g6.md)介绍了如何读取 kgdiff 能读的任何文件，并用 AntV G6 画出来。审阅 diff 时，查看器已经可以让你四处看看：按 `/` 搜索整张图，点击未变的节点查看详情，在“仅看变更”视图中扩大上下文。

## 运行 kgdiff 需要什么？

命令行和在 Node 中使用的库需要 Node.js 22 或更高版本，查看器需要主流现代浏览器。
