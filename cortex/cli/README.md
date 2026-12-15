# Cortex CLI

在仓库根目录运行 `npm --prefix cortex/gui run release`，生成 `cortex/target/release/cortex`。下面的命令假定该目录已在 PATH 中，样本文件叫 `sample.ktr`。

## 一次加载，多次查询

```sh
cortex --api 1 batch sample.ktr --prefer-atr --metrics --progress
```

保持进程和标准输入打开，按需逐行发送 JSON。每行响应都会立即写入标准输出，可以看完上一页再构造下一条请求。

```jsonl
{"id":"1","command":"session","args":{"view":"prepare"}}
{"id":"2","command":"session","args":{"view":"status"}}
{"id":"3","command":"calls","args":{"sort_by":"total_steps","min_steps":"100","page_size":20}}
{"id":"4","command":"strings","args":{"view":"summary","min_chars":8}}
{"id":"5","command":"session","args":{"view":"close"}}
{"id":"6","command":"session","args":{"input":"second.atr","view":"prepare"}}
```

- `status` 查看当前绑定和索引状态，`prepare` 预热主索引。也可以直接查询，首次需要索引时自动加载。部分统计会在首次使用时计算。
- `close` 仅在 batch 中可用，释放主文件、对比文件和查询缓存。用 `args.input` 绑定下一个文件。关闭标准输入会结束进程。
- 每次返回一页。若 `page.has_more` 为真，重发相同查询参数并把 `page.next_cursor` 放入 `args.cursor`。即便本页没有结果也应检查游标。单次命令可用 `--format jsonl` 自动读完。
- 单条请求可传 `timeout_ms`，或在执行中按 Ctrl+C 取消。中断后可以继续发送请求。若源文件已变化，关闭会话后重新绑定。

## 复用已有 ATR

```sh
cortex --api 1 index sample.ktr --out sample.atr
cortex --api 1 session sample.ktr --view prepare --prefer-atr --metrics
```

`--prefer-atr` 默认关闭。batch 仅在启动时接受此选项。读取 KTR 的逻辑索引时，Cortex 会尝试同目录、同文件名的 `.atr`。命中时 `source.kind` 仍指向 KTR，`backend` 为 `atr`。原始字节和记录仍取自 KTR。直接打开 ATR 可使用归档中的批注和别名。

| archive_cache | 含义 |
| --- | --- |
| off / pending | 未启用或尚未触发索引加载 |
| hit | 已恢复来源匹配的 ATR 索引 |
| missing / invalid | 没有可用的同名文件，或归档读取失败 |
| unverified | 缺少来源标记或来源不匹配 |
| attachments | 当前命令附加了 SO 或符号映射 |

来源标记使用规范路径、文件大小、修改时间及可用的创建时间。它用于判断本地缓存是否可复用，无法证明文件内容完全一致。旧归档仍可显式打开。自动复用失败时回退到 KTR，不创建或覆盖归档。取消和超时会终止本次请求。

## 性能和进度

`--progress` 和 `--metrics` 将 JSONL 写到标准错误，使用 `id` 与标准输出中的请求对应。两者也可按请求设置为 `true`。

- `progress` 显示 `parse` 或 `restore` 的开始、进行、完成和中断。解析时给出读取字节数，恢复时字节数为空。
- `metrics` 每个成功响应一条。`total_us` 包含请求准备 `open_us`、索引加载 `index_us`、查询 `query_us`、JSON 编码 `serialize_us` 和输出 `output_us`。批次启动和等待输入的时间不计入单条请求。
- `ktr_build` 细分原始记录读取、解析、队列等待和索引写入。`writer_us` 与前三项并行，不能相加计算总耗时。`index_ready_at_start` 表示请求开始时主索引已就绪。`continued` 表示续页。`peak_rss_bytes` 是进程历史峰值，平台无法提供时为空。

## 查询范围和排序

```sh
cortex --api 1 calls sample.atr --view list --min-steps 100 --sort-by total_steps
cortex --api 1 stats sample.atr --group function --min-self-steps 50 --sort-by self_steps
cortex --api 1 strings sample.atr --view summary --min-chars 8
cortex --api 1 strings sample.atr --view dynamic --text "root one" --exact
```

`calls list` 以单次调用为单位，默认按线程和调用起点升序。`--min-steps` 包含子调用，`--min-self-steps` 仅统计自身，阈值均包含等号。按步数排序时默认降序，`--direction asc` 可改为升序。步数不等于耗时。

`stats` 支持对 `function`、`module`、`thread`、`instances` 过滤和排序。前三者默认按自身步数，实例默认按总步数。`total_steps` 在统计结果中对应 `inclusive_steps`。选择步区间时，Calls 用完整调用筛选，Stats 用区间内的统计结果筛选。阈值不改变选区总量和原始直方图。

`strings summary` 按完整文本合并，`histories` 是原始历史条数，`occurrences` 是这些历史中的观测次数之和。多线程之间的逻辑步号不可比较，跨线程时 `first_seen` 和 `last_seen` 为空。指定 `--tid` 后可查看单线程位置。

`summary` 和 `dynamic` 默认查询全局，均支持 `--tid`、`--inv`、`--call` 和 `--scope self|subtree`。调用范围以历史的首次出现位置筛选，次数保留原始历史口径。`--exact` 要求提供 `--text`。前缀和后缀仍是独立文本。

## 证据和完整性

`memory --view trace` 的 `source` 是该区间的最近观测位置，可能来自读、写或快照。`known` 表示存在字节值，旧值也可能为真。查看 `validity` 区分当前可用、可能过期、生命周期边界和未知。`evidence` 标记证据来自访存、模型、生命周期、冲突或无记录。`confidence` 表示可信度。历史访问使用 `search --view accesses`。

`page.complete` 表示分页是否结束。`references` 和 `taint` 的 `data.stop` 描述分析终止原因，分支定义使用 `data.definition.stop`。`complete` 只在已解析或已覆盖时为真。遇到边界、缺口、证据不足、未建模行为、冲突或上限时检查 `code`、`reason` 和 `step`。没有足够证据时保留中断。

### 污点摘要和分组

`taint` 的 `data.summary` 累计到当前页末尾。原始节点数 `nodes`、依赖边数 `edges`、分组数 `groups` 均按折叠前的结果统计。`min_step` 和 `max_step` 表示依赖节点覆盖的最小、最大步号，无节点时均为 `null`。范围中可能有与依赖无关的步骤。

- `partial` 表示还有下一页，包括扫描预算用尽但尚未命中节点的情况。
- `complete` 表示来源已解析或跟踪值已被覆盖。
- `interrupted` 表示仍有未确定的依赖。查看 `data.stop.step`、`code`、`reason` 和 `missing_evidence`。线程首尾没有对应指令时步号为 `null`，无法确定具体缺失项时 `missing_evidence` 为 `null`。

正向和反向查询默认返回原始节点。`--group-by call` 按扫描顺序折叠同一调用、同一函数名下连续出现的节点。每组的 `group_step` 为该组在扫描方向上遇到的第一个节点步号。离开调用再返回会另起一组。单组跨越扫描预算时可以分段返回，用相同的 `group_step` 识别，`node_count`、`edge_count` 和步号范围只覆盖当前段。

```sh
cortex --api 1 taint run.atr --view forward --tid 7 --step 0 --at before --reg X0 --group-by call
cortex --api 1 taint run.atr --view forward --tid 7 --step 0 --at before --reg X0 --group-by call --expand 0
```

展开时以相同查询条件重新请求，`--expand` 取上一条查询返回的 `group_step`。用 `kind` 区分原始节点 `node` 与折叠行 `group`。切片 JSON 始终保留原始节点，在 `summary.dependencies` 中提供统计，在 `summary.stop` 中提供完整性和诊断。

## 查看命令契约

```sh
cortex --api 1 --help
cortex --api 1 strings --help
cortex --api 1 schema --command strings --part examples
```

`--part` 可选 `args`、`result`、`errors` 或 `examples`。省略时返回完整定义。命令行使用连字符，JSON 参数使用下划线。
