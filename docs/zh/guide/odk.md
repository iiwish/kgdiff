# 审阅 ODK 本体变更

在 [Ontology Development Kit（ODK）](https://incatools.github.io/ontology-development-kit/) 仓库里审阅 PR 时，**先比较两个分支上的编辑文件**。如果维护者只改了一个父类，审阅者应该能直接看到这次移动，而不必从重新构建导入本体产生的差异里找它。

## 选择比较对象

- **审阅术语修改**：比较 PR 和基准分支上同一路径的 `src/ontology/*-edit.obo` 或 `*-edit.owl`。kgdiff 只读文件本身，不加载它导入的其他本体。
- **审阅发布内容**：比较两次发布的[同一种产物](https://oboacademy.github.io/obook/explanation/owl-format-variants/)。关注项目自身的公理时选 base；要看合入的外部本体和推理得到的关系时选 full。根据下游用户实际使用的文件选择。
- **修改了导入、模板或构建流程**：还要比较生成的产物，因为编辑文件可能根本没变。在两个版本上用相同版本的 ODK 构建同一目标，再用 `kgdiff old/base.owl new/base.owl --match id -o release.html` 比较结果。拿编辑文件和发布文件互比，会把人工修改和构建带来的差异混在一起。

## 添加 PR 检查

将下面的工作流放在 `.github/workflows/ontology-review.yml`，与 ODK 的检查并行运行。比较 OBO 编辑文件不需要先运行 ODK 构建。只审阅一个本体时，可以把 `paths` 和 `files` **两处**的模式都替换成具体路径。

```yaml
name: Ontology review

on:
  pull_request:
    paths:
      - "src/ontology/*-edit.obo"

permissions:
  contents: read
  pull-requests: write

concurrency:
  group: ontology-review-${{ github.event.pull_request.number }}
  cancel-in-progress: true

jobs:
  review:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
        with:
          fetch-depth: 2
          persist-credentials: false
      - uses: iiwish/kgdiff@v0
        with:
          files: "src/ontology/*-edit.obo"
          args: >-
            --match id
            --hierarchy is_a --hierarchy part_of
```

默认检出的是 PR 的合并提交，深度 2 包含它在基准分支上的父提交。Action 逐个比较匹配到的文件与该父提交中的版本。发现变更时生成审阅结果，不会仅因有变更就让检查失败。权限、版本固定和构建产物见[在 CI 中审阅变更](ci.md)。

- **匹配术语**：`--match id` 按稳定 ID 配对，不按名称相似度猜测。`replaced_by` 等明确的替换提示仍然有效。
- **指定父级关系**：每个 `--hierarchy` 指定一个谓词，合在一起替换全部默认值。保留 `is_a`；只有当文件里的关系 ID 确实是 `part_of`，且希望将它的变化显示为移动时，才保留第二项。
- **排除噪声**：如果构建时会重写术语的 `creation_date`，在 `args` 末尾加上 `--ignore-attr creation_date`。人工维护的日期应保留。对于 RDF 字面量，使用报告中显示的属性名，例如 `--ignore-attr dcterms:date`。OBO 文件头的 `data-version` 和本体的 `owl:versionIRI` 属于版本元数据，不是要忽略的术语属性。

## 编辑文件是 OWL 时

如果内容是 RDF/XML，将两处模式换成 `src/ontology/*-edit.owl`，并使用 `args: --match id`，保留包括 `rdfs:subClassOf` 在内的默认层级关系。不能只凭扩展名判断格式。以 `Prefix(` 或 `Ontology(` 开头的是 OWL 函数式语法。用 [ROBOT](https://robot.obolibrary.org/convert.html) 分别转换两个版本，各自使用对应的目录映射和导入文件，再比较得到的 RDF/XML 文件：

```sh
robot convert --input old/src/ontology/demo-edit.owl --format owl --output old.owl
robot convert --input new/src/ontology/demo-edit.owl --format owl --output new.owl
kgdiff old.owl new.owl --match id -o review.html
```

这里的 `old/` 和 `new/` 是两份检出的仓库，`demo` 代表本体 ID。只在 Action 的工作目录里转换 PR 这一侧，基准提交中的文件仍是原格式。

## 阅读审阅结果

同仓库的 PR 有图谱变更时，Action 会更新同一条评论。先看 **Review first** 里的定义变更，再下载 HTML 报告查看相关术语及相邻节点。来自 fork 的 PR 不会收到评论，在工作流的任务摘要和构建产物里查看结果即可。

以 [Uberon PR #3794](https://github.com/obophenotype/uberon/pull/3794) 为例。在本地用 kgdiff 0.12.7 和上面的参数运行 Action 的比较步骤，比较合并提交 `41ac39f` 和第一父提交 `2719f06` 中的 `uberon-edit.obo`，得到 **11 处变更，分为 3 组**。其中两组是对已有术语的修改，另一组包含两个新术语和七条关系。日志里两侧都有未声明端点的警告，先核实这些 ID 是否来自导入的本体，再判断是否缺少术语。

下图截自 [kgdiff PR #199 的真实评论](https://github.com/iiwish/kgdiff/pull/199#issuecomment-7667762781)，使用的是 [OBO 示例](../../../examples/datasets/ontology-release)，不是上面 Uberon 的运行结果。

![GitHub Actions 评论：58 处变更分为 22 组，其中 9 组涉及定义，需优先审阅](../../images/odk-pr-comment.png)

第一项合并将两个废弃术语归到同一个替代术语下。审阅时应确认替换目标和沿用的关系是否符合维护者的意图。

## 与 ROBOT 配合使用

用 [ROBOT diff](https://robot.obolibrary.org/diff.html) 核对增删的具体公理，尤其是复杂类表达式的变化。对上面同一对文件运行：

```sh
robot diff --left old.owl --right new.owl --output axioms.txt
```

例如，把 Pie 的父类从 Menu item 改为 Dessert，ROBOT 会列出删除和新增的两条 `SubClassOf` 公理。kgdiff 将它们归为一次移动，并显示原父类和新父类。图谱没有差异不代表逻辑等价。保留 ODK 的推理和质量检查；映射范围与限制见[本体：OBO 与 OWL](ontologies.md)。
