# Cortex CLI v1 设计与验收规范

本文约定给 AI 和脚本使用的本地命令行接口。运行 `cortex --api 1 schema` 查看命令目录，用 `cortex --api 1 schema --command decode` 查看具体参数和返回结构。示例使用构造数据。Windows 下的可执行文件为 `cortex/target/release/cortex.exe`。CLI 只处理指定的离线文件，不提供 MCP、HTTP 或后台服务。CLI 协议版本独立于 KTR、ATR 版本，采集端、内核和现有文件布局保持兼容。

首要验收条件是调用方能从任意已保存的位置取回证据，也能以有限内存从头读到尾。分析结果必须能定位回原始步骤或文件位置。对采集时漏掉的内容、归档没有保留的内容和分析无法判定的内容，分别标明原因。

[命令清单](#commands) · [坐标与完整性](#coordinates) · [返回协议](#protocol) · [全量访问](#access) · [进阶分析](#analysis) · [文件和会话](#files) · [实现与验收](#acceptance)

<a id="commands"></a>

## 1. 命令清单

固定 15 个顶层命令。每一行对应一种需要由 Cortex 负责的能力。视图共享同一份数据和参数规范。

| 层次 | 命令 | 分析者要回答的问题 | 主要返回单位 |
| --- | --- | --- | --- |
| 访问 | `info` | 这份日志有哪些线程、映射、符号、采集限制和可用数据？ | 摘要、线程、采集批次、映射、符号、文件区段 |
| 访问 | `decode` | 第 N 步发生了什么？能否按顺序读完每一步和原始文件？ | 逻辑步、物理记录、原文件字节块 |
| 访问 | `search` | 哪些步骤满足指令、位置、寄存器、访存或事件条件？ | 命中步骤或单次访问 |
| 访问 | `memory` | 某一步前后，指定地址的哪些字节有证据？ | 按地址连续的字节区间 |
| 访问 | `calls` | 哪次调用执行了这里？父子关系、参数和返回情况如何？ | 未折叠的调用实例 |
| 访问 | `strings` | 记录中观察到哪些字符串，在哪里、何时出现？ | 动态字符串历史或静态字符串 |
| 分析 | `cfg` | 一次调用实际走过哪些块、边和循环？ | 位置、基本块、边、循环 |
| 分析 | `stats` | 步数集中在哪些线程、函数、调用栈或时间区间？ | 分组、栈帧、实例分布、时间桶 |
| 分析 | `diff` | 两次执行的路径从哪里分开？各函数的工作量变化多少？ | 首个差异或函数差异行 |
| 分析 | `check` | 哪些数据可信，有哪些缺失、断点和异常？ | 检查摘要与可回查的问题 |
| 支撑 | `index` | 如何创建 ATR 并为反复查询建立可选的检索索引？ | 归档或检索索引回执 |
| 支撑 | `batch` | 多次提问如何复用同一份已打开的索引？ | 每个请求一页 JSON |
| 支撑 | `schema` | 当前程序接受哪些参数、返回哪些字段和枚举？ | 命令目录或 JSON Schema |
| 支撑 | `notes` | GUI 里保存过哪些书签、批注和别名？ | 标记或别名 |
| 文件 | `split` | 如何按线程和采集批次导出较小的原始日志？ | 拆分回执与文件清单 |

不另设 `threads`、`registers`、`context`、`xrefs`、`callers`、`callees`、`hotspots`、`timeline`、`flamegraph` 或不同类型的 `compare-*` 命令。它们分别由 `info` 视图、`decode` 投影和窗口、`search` 条件、`calls` 关系、`stats` 分组、`diff` 模式组合得到。排序、分页、字段投影和序列化只实现一次。

### 推荐的读取顺序

```powershell
cortex --api 1 schema
cortex --api 1 info run.ktr --fast
cortex --api 1 index run.ktr --out run.atr
cortex --api 1 index run.atr --accelerate
cortex --api 1 info run.atr --view threads
cortex --api 1 check run.atr --level full
cortex --api 1 decode run.atr --tid 42 --start 0 --end 100 --fields pc,insn
cortex --api 1 stats run.atr --group function --tid 42
cortex --api 1 calls run.atr --tid 42 --target 0x71001000
cortex --api 1 diff run.atr --mode path --left-tid 42 --left-call 8 --right-tid 42 --right-call 19
```

已有 ATR 可直接打开。`--accelerate` 可选，适合在同一大归档上反复搜索。临时查 KTR 也能使用逻辑命令，按需建立内存或临时索引。仅 `index` 和 `split` 写持久文件。读取、诊断、附加符号、比较和批处理都不得改写输入。

大文件建议先执行一次 `index`，再用 `batch` 复用已打开的 ATR。全量读取可选 `--format jsonl`，按页消费 stdout。独立进程读取 KTR 的逻辑步需重新创建临时索引。倒序读取物理记录并请求逻辑关联时，可能需要重放更早的记录。只需物理内容时可用 `--fields byte_offset,byte_len,record_base64` 免去关联计算。

分析时可以按证据逐层缩小范围。例如 `stats --group function` 找到工作量较大的函数，取 `key` 传给 `calls --target`，用返回的 `tid,call_id` 限定 `search`，从命中项取 `step` 调用 `decode`。如果发现访存事件，`address,size` 就是 `memory --address` 和 `--length` 的输入。整个过程无需解析展示文本或猜测行号。

<a id="coordinates"></a>

## 2. 坐标、来源和完整性

### 2.1 三种访问单位

| 单位 | 主键 | 序号与顺序 | 保证 |
| --- | --- | --- | --- |
| 原文件字节 | `source_id, byte_offset` | 文件首字节为 0，按偏移递增 | `decode --view bytes` 可重建所给文件，包括头尾、未知字段和损坏区 |
| KTR 物理记录 | `source_id, raw_index` | 正文首条为 0，按落盘顺序 | `decode --view raw` 包含全部可解析的指令类记录、控制记录和独立快照 |
| 逻辑步 | `trace_id, tid, step` | 每个线程按核心重排规则从 0 编号 | `decode --view steps` 与同版 GUI 的索引逐步一致，包括保留的边界行 |

- `source_id` 是本次输入文件快照的标识。`trace_id` 标识固定的逻辑索引及其编号规则。二者均为不透明字符串。仅访问原文件时 `trace_id` 可为 `null`。不同文件间禁止只凭文件名、大小、头部或同一 PC 认定同源。KTR 与其 ATR 的步骤可按线程和步号核对，除非有明确的来源证明，否则不要假设二者 ID 相同。
- 实现须能跨进程重建标识。绑定规范路径、文件身份、长度、修改代次与索引算法版本，读取前后检查变化。可用已验证的内容摘要加强校验。返回 `identity_basis=metadata|sha256`，前者只提供变更检测，不能证明内容相同。无需每次翻页重算整份大文件的摘要。批注修订、附加 SO 和解析器变化须使依赖它们的游标失效。
- `tid` 是线程号。`invocation_id` 是采集端批次号，`--inv` 只筛选该值。`call_id` 是线程调用树中的节点号，`--call` 选择一次具体调用。`segment_id` 是线程内连续记录段号，从 0 开始。上述 ID、结果序号、文件顺序互不替代。数值 0 有效，未记录为 `null`。
- 先建立每个线程的完整逻辑顺序，再按范围、批次、调用和其他条件筛选。分页、倒序、搜索和投影均保留原步号。多线程默认按 `(tid, step)` 排序，仅用于展示。不能据此推断跨线程先后关系。
- 所有区间为左闭右开 `[start,end)`，包括步、文件字节、记录、地址和分桶。`--start` 缺省 0，`--end` 缺省对应单位的总数。`[n,n)` 合法且为空，越界、倒置或算术溢出报错。需要非空输入的视图单独说明。现有核心中使用闭区间的接口由适配层在判空后转换。
- 需要定位到单线程时，独立命令和 `batch` 都优先使用显式 `--tid`。省略时仅在输入恰有一个线程时自动选中。多线程有歧义时返回 `INVALID_ARGUMENT` 和候选线程。`diff` 左右两侧分别判断。允许全线程的命令在省略线程和局部限制时遍历所有线程。未知线程、调用和越界单步报错，条件筛选无匹配时返回成功空页。
- 调用点归调用者。核心节点的 `start_step` 是非根节点的调用点，`end_step` 是闭端点。对外统一返回 `callsite_step`、`body_start`、`body_end`。根的调用点为空，正文从自身首步开始。非根正文为 `[start_step+1,end_step+1)`，可为空。`--scope self` 仅取节点自己的行，`inclusive` 包含子孙正文。`--scope` 需配合 `--call`，默认 `inclusive`。空正文仍可通过 `calls` 访问。

### 2.2 输入能力

| 输入 | 逻辑读取与分析 | 物理读取与限制 |
| --- | --- | --- |
| KTR v1/v2 | 由同一套核心按需索引 | 支持原始记录和完整文件字节。缺失的尾部元数据不补零 |
| ATR v5 | 可以独立读取保存的逻辑索引、调用、分段、访问、字符串历史和批注 | 字节视图读到 ATR 自身。无法从归档还原原 KTR 的文件偏移、落盘顺序或未挂接快照 |
| ATR v1–4 | 按现有规则在同目录定位原 KTR，核对头和大小，重建后报告 `origin_check=metadata`，建议另存 ATR v5 | 缺失或不匹配时报错。原始读取须显式以 KTR 为输入。需要的静态 SO 要重新附加 |
| 头、正文或尾部损坏 | 明确报告最后可信位置及未检查范围 | `bytes` 只依赖文件可读性。`raw` 遇无法确定下一记录边界时停止并报错，禁止猜测跳过 |

`info` 必须分别报告采集声明的步数、物理记录数、快照数、索引逻辑步数、可确认的指令行数，以及子集来源。不得用其中一个数字代替其余数字。`capture.integrity=complete|partial|unknown` 只描述采集证据。`capture.subset` 描述是否拆分和截取。查询是否成功看 `ok`，能否继续看 `page.has_more`，本次查询的结果是否读完看 `page.complete`。`cfg` 还要检查 `data.truncated`。读完整个子集也不能宣布原始采集完整。

<a id="protocol"></a>

## 3. 统一调用契约

### 3.1 入口与参数

```text
cortex --api 1 <command> [<input>] [options]
cortex --api 1 [<command>] --help
cortex --api 1 schema [--command <command>]
cortex --api 1 batch [<input>] [--stdin] [--other <input>] [--symbol-source <original.ktr>] [--symbol-map PATH] [--so <file>]
```

`--help` 和 `-h` 无需输入文件，返回 JSON 命令目录或子命令用法、选项与示例，成功退出码为 0。

保留不带 `--api 1` 的现有 `info/decode/calls/split` 入口和帮助。旧 `--json`、`--dot`、`--maps`、`--syms`、`--full-regs`、`--limit`、`--max-depth`、`-o` 和旧参数的语义维持原样。旧 `decode --start` 可能跳过过滤后的结果，旧 `calls --limit` 和 `split --limit` 控制输入量。v1 中只有 `calls` 接受 `--limit`，含义为页长。`split` 限制输入量用 `--max-input-steps`。

| 通用选项 | 适用范围与默认值 |
| --- | --- |
| `--format json\|jsonl` | 默认 `json`，一次一页。`jsonl` 自动跟随游标到结束，每行一个完整页。`batch` 固定为逐请求一页，写命令固定为单个 JSON 回执 |
| `--page-size N` | 列表每页最多 N 行，默认 100，范围 1–4096。无全局条数上限 |
| `--max-bytes N` | 单页 UTF-8 序列化上限，含信封和换行，默认 1048576，范围 4096–67108864。错误尽量缩小，保证能报告原因 |
| `--cursor TOKEN` | 从下一位置继续，重新传入相同查询。只允许改变页长、字节预算、超时、输出格式、请求 ID、纯展示参数（字段、详情级别、文本切片、内存编码）和 `search` 的单页扫描预算。`cfg --scan-steps` 必须保持不变 |
| `--fields a,b` | 列表项的顶层字段白名单，始终保留该视图的主键、必要的类型和定位字段。未知字段报错。指定时覆盖默认投影 |
| `--direction asc\|desc` | `decode` 的步范围和物理记录、`search`、`calls` 的列表可用。默认升序，倒序翻转整个排序键 |
| `--timeout-ms N` | 正整数，默认不限时。每个请求独立计时，超时返回错误，不返回伪造的成功尾页 |
| `--so PATH` | 有符号解析或静态数据需求的逻辑查询，可重复。按显式文件顺序附加，只影响当前进程。附加失败报告具体文件和原因 |
| `--symbol-source PATH` | 为 ATR v5 绑定原始 KTR 的内嵌符号，适用于 `info` 的概览和符号、`decode --view steps`、`search`、`diff` 左侧及 `batch` 启动时的主输入 |
| `--symbol-map PATH` | 载入 UTF-8 名称映射，适用于 `decode --view steps`、`search`、`calls`、`stats` 及 `batch` 启动时的主输入。不写入 ATR、批注或 KTR |
| `--address-mode auto\|exact` | 仅与 `--address` 同用。`memory --view trace`、`search`、`strings --view dynamic`、`info --view maps` 默认按下文处理 ARM64 顶字节，`exact` 始终比较完整 64 位地址 |
| `--tid T --start A --end B --inv I --call C --scope S` | 仅在各命令列出的作用域内接受。多个限制取交集，范围永远在筛选前解释 |

命令行中无值开关表示布尔真，缺省为假，枚举使用小写。参数表里的 `|` 表示互斥选项，方括号表示可选，用法行省略的通用参数依本节适用范围继承。文本字段默认区分大小写。重复的单值参数、未知选项、冲突选项和当前视图无效的选项一律报 `INVALID_ARGUMENT`。路径使用原生文件系统参数，输出统一为 UTF-8。机器模式 stdout 仅有数据，进度和诊断写 stderr，禁止 ANSI 颜色、表格、BOM 或额外提示。

### 3.2 类型与缺失值

下文用 `字段:类型`、`T?`、`T[]` 表示字段、可空值和数组。未标类型的计数、步号、文件位置、长度、时间戳、修订号均为 `U`，名称、路径、标签和枚举为字符串，开关为布尔值。所有 JSON 键采用 `snake_case`。

| 记号 | JSON 值与规则 |
| --- | --- |
| `U`、`I` | 无符号 64 位整数和有符号差值输出十进制字符串，如 `"0"`、`"-19"`。禁止指数、前导加号和无意义的前导零。差值允许覆盖两个 U 相减的完整范围。`batch` 的 U 输入还接受范围内的非负 JSON 整数 |
| `N` | 范围确定在 32 位内的整数用 JSON number，包括 `tid`、`invocation_id`、`call_id`、`parent_id`、深度、CPU、标志位、页长、桶数、版本号、枚举编号和子项下标。PID 为有符号 32 位。显式标为 U 的 ID 和计数始终输出十进制串 |
| `A`、`W`、`B` | 地址、模块偏移、寄存器、机器字值、掩码用 `0x` 加 16 位小写十六进制串，指令字用 8 位，单字节用 2 位。命令行和 `batch` 输入均接受 `0x` 后 1 至相应上限位的十六进制数字，大小写均可，输出补齐。模块偏移 `--offset` 也接受无符号十进制数，`0` 等价于 `0x0`，`batch` 中可传 `0`、`"0"` 或 `"0x0"`。文件偏移统一用 U |
| `D` | 非整数统计量用十进制字符串，最多六位小数，四舍五入后去掉尾零。空样本或分母为零时为 `null` |
| `Loc`、`CallRef` | 分别为 `{tid:N,step:U}`、`{tid:N,call_id:N}`。来自左右两侧时由所在对象指定来源。单源项可以将定位字段平铺 |
| `Site` | `{tid,step,call_id,pc:A,module:string?,module_offset:A?,symbol:string?,insn:W?,mnemonic:string?,operands:string?}`。位置无法解析时保留原 PC |
| `confidence` | `observed` 直接记录，`derived` 按规则计算，`inferred` 由有限观察推断，`unknown` 证据不足。按字段或元素给出，不能用整个文件的状态替代 |
| `Bytes` | 标明字段后缀 `_base64`，标准 Base64 编码并带填充。按原文件或地址递增顺序，禁止为展示而反转字节 |

已请求但不可知的字段返回 `null`，用相邻的 `reason`、`confidence` 或同级 `unavailable` 字典说明字段名和原因。通用原因有 `not_recorded`、`not_indexed`、`not_scanned`、`not_applicable`、`unmapped`、`boundary`、`corrupt`。明确没有元素才用 `[]`。未投影的字段直接省略。整项能力不可用时返回 `CAPABILITY_UNAVAILABLE`，禁止用成功空页表示。输入文本、符号名和批注按普通字符串转义，禁止当作命令执行。

### 3.3 页信封

所有命令使用同一外层结构。下面是 `decode run.atr --tid 42 --start 10 --end 12 --fields pc,insn --page-size 1` 的首个返回页。示例中的标识和游标只作展示。

```json
{
  "schema_version": 1,
  "command": "decode",
  "id": null,
  "ok": true,
  "source": {
    "kind": "atr", "version": 5, "source_id": "s1", "trace_id": "t1",
    "identity_basis": "metadata", "file_bytes": "8600"
  },
  "scope": {
    "view": "steps", "tid": 42, "start": "10", "end": "12",
    "direction": "asc", "fields": ["pc", "insn"]
  },
  "data": {"unit": "step"},
  "items": [
    {"tid": 42, "step": "10", "pc": "0x0000000071001010", "insn": "0xd503201f"}
  ],
  "page": {
    "returned": 1, "total": "2", "scanned": "1", "complete": false,
    "has_more": true, "next_cursor": "c1", "stop_reason": "page_size"
  },
  "warnings": [],
  "error": null
}
```

- `schema_version:N` 是机器协议主版本。`id:string?` 仅批处理使用。`source` 固定为 `{kind:ktr|atr|unknown,version:N?,source_id:string,trace_id:string?,identity_basis:metadata|sha256,file_bytes:U}`，描述实际打开的文件。未知格式的字节视图允许 `kind=unknown,version=null`。`schema` 和未能打开文件时为 `null`。双源查询的右侧放在 `data.right_source`。
- `scope` 回显规范化的有效视图、区间、条件、方向和投影，省略未使用的选项。`data` 放查询级摘要及单位，可为空对象。`items` 永远为数组。后文列出各视图的 `data` 和单行字段，未另列 `data` 的列表只返回 `unit`，取对应视图或分组名。单值结果只放 `data`，`items=[]`。未另列投影时返回视图列出的全部字段。
- `page.returned:N` 等于本页数组长度。`total:U?` 为本查询筛选后的总行数，未知可空，无需为了预先计数扫描一遍。`scanned:U?` 为本页推进的输入单位数，聚合等无对应量时为空。单值成功页 `returned=0,total="0",scanned=null`。
- 成功终页为 `complete=true,has_more=false,next_cursor=null,stop_reason=end`。成功非终页为 `complete=false,has_more=true`，有非空游标和 `page_size|byte_budget|scan_budget|error_pending` 之一。`has_more` 表示还有待处理的位置，下一页可能没有匹配项。不可根据空页、短页或 `total` 停止。
- `warnings` 为 `{code,message,count:U,first:Loc?}[]`，按原因汇总，详细异常通过 `check` 定位。警告不得掩盖丢行、失败或无法满足的显式请求。失败页 `ok=false,data=null,items=[],page=null,error` 非空。脚本只判断稳定代码和字段，显示文案可以本地化。

### 3.4 完整遍历和资源边界

1. 对同一快照、同一参数，排序与平局处理确定。游标不透明、版本化、可跨进程且可重放，绑定输入双方、依赖修订、索引规则、影响行集合的参数及排序。投影不改变行集或顺序，允许在同一位置调整。保存下一扫描位置，必要时包含同一步内的访问序号、批次或块内偏移。不能只保存上一条命中的步号，也不能依赖已退出进程的对象地址。
2. 页长限制输出行数，字节预算限制整页，`search --scan-steps` 限制本次检查的候选步数。达到预算时只提交完整行。未发出的行留在下页。每个成功的非终页必须推进位置，包括零命中页。逐次跟随到终页的拼接结果必须与无分页的同一查询完全一致。
3. 单行放不下时先提交本页已容纳的完整行。若首行仍超预算，返回 `ITEM_TOO_LARGE`，给出 `details.required_bytes:U`、主键和建议投影。信封、摘要或单值回执自身超预算时返回 `RESPONSE_TOO_LARGE`，给出最小预算和超限组件，精简错误中的回显。写命令在提交前验证回执预算。不得把已提交的写入误报为可直接重试。
4. 可在原请求游标处用 `--page-size 1` 和更小的 `--fields` 重读目标行。超长文本显式传 `--text-offset U` 或 `--text-length N` 时，才将指定字段替换为 `{offset,total_bytes,bytes_base64,next_offset:U?}`。按原文筛选排序，按 UTF-8 字节切片。限 `info` 的映射路径或符号名、`strings` 的 `text` 和 `notes` 的 `note/name`，须显式投影一个待切片字段。长度 1–65536，缺省 4096，偏移缺省 0。偏移达到或超过行长返回空片和空续点。固定原游标、原行主键和页长 1，依次传入 `next_offset`，拼完该行再使用 `page.next_cursor` 前进。第一页重读时始终省略原游标。
5. `raw` 页中途遇到无法确定边界的坏记录，若已有可信行，先返回这些行，`stop_reason=error_pending`，游标指向首条坏记录。下一页或首行就损坏时返回 `CORRUPT_INPUT`，在 `details` 标明 `raw_index,byte_offset`。显式指定 `--end` 读取此前的有效前缀时不得因预扫坏尾而失败。必要时关联位置返回未知，文件剩余部分仍可经 `bytes` 读取。
6. `--format jsonl` 无需额外开始或结束帧，逐页写出并刷新。成功必须收到 `complete=true` 的尾页及退出码 0。中途失败追加错误页并非零退出。缺尾页、半行、进程异常退出均视为未完成。可用最后一个完整成功页的游标恢复。写命令、`batch` 与单值命令不接受分页游标。
7. 大文件允许索引和外部排序，不得为返回一页先构建整份展开后的 JSON。禁止静默取前 N 个命中、实例、差异、错误或边。聚合先覆盖完整选区再排序分页，禁止对单页输入计算全局统计。释放临时资源，进度和取消均以请求为边界。

### 3.5 错误与退出码

```json
{
  "schema_version": 1, "command": "decode", "id": null, "ok": false,
  "source": {"kind": "atr", "version": 5, "source_id": "s1", "trace_id": "t1", "identity_basis": "metadata", "file_bytes": "8600"},
  "scope": {"view": "raw"}, "data": null, "items": [], "page": null, "warnings": [],
  "error": {
    "code": "CAPABILITY_UNAVAILABLE", "message": "读取原始记录需要 KTR 文件",
    "retryable": false, "details": {"required": "ktr_raw", "input_kind": "atr"}
  }
}
```

| 退出码 | 稳定代码 | 调用方处理 |
| --- | --- | --- |
| 0 | 成功，`error=null` | 包括无匹配、正常非终页、发现差异、诊断发现问题 |
| 2 | `INVALID_ARGUMENT`、`UNSUPPORTED_API`、`INVALID_REQUEST`、`ITEM_TOO_LARGE`、`RESPONSE_TOO_LARGE` | 修正参数、协议或预算 |
| 3 | `UNSUPPORTED_FORMAT`、`CORRUPT_INPUT`、`SOURCE_REQUIRED`、`SOURCE_MISMATCH`、`CAPABILITY_UNAVAILABLE`、`NOT_FOUND`、`OUT_OF_RANGE`、`INVALID_CLOCK` | 检查输入、位置和所需能力 |
| 4 | `INVALID_CURSOR`、`STALE_CURSOR`、`SOURCE_CHANGED` | 查询不符或令牌损坏、版本或文件变化、读取中变化。重新确定快照再遍历 |
| 5 | `IO_ERROR`、`OUTPUT_EXISTS`、`RESOURCE_EXHAUSTED` | 检查路径、写入状态和可用资源 |
| 6 | `CANCELLED`、`TIMEOUT` | 从上次已提交位置继续，写请求先检查回执和目标 |
| 7 | `BATCH_PARTIAL` | 批处理正常读到 EOF，但至少一项失败，逐行检查 |
| 8 | `INTERNAL_ERROR` | 保留最小请求和诊断信息 |

`error.retryable` 表示原请求不改参数能否重试。`details` 可带 `field`、`expected`、`actual`、`tid`、`step`、`raw_index`、`byte_offset`、`last_good_offset`、`path`、`committed`，按已知情况提供。解析命令前失败时 `command`、`scope` 可空。输出管道已断开时只能保证非零退出。

<a id="access"></a>

## 4. 全量访问

### 4.1 `info` — 建立目录

```text
info <input> [--view overview|threads|invocations|maps|symbols|sections] [--fast]
info <input> --view invocations [--tid T]
info <input> --view maps [--module PATH] [--address VA [--address-mode auto|exact]] [--text TEXT]
info <input> --view symbols [--module PATH] [--address VA] [--text TEXT] [--symbol-source original.ktr]
```

默认 `overview`。`--fast` 只用于摘要，读取头、尾和已有目录，不强制建立索引。普通摘要和 `threads` 必须拿到实际线程计数。快速模式中未知的数量返回 `null`，不可照搬尚未加载时的 `loaded_steps=0,threads=[]`。详单一律分页。

| 视图 | 返回结构 |
| --- | --- |
| `overview` 单值 | `data` 含 `arch, target_pid:N, module_name, module_base:A, entry_pc:A, ranges:[{start:A,end:A}], origin, index, counts, capture, capabilities` |
| `threads` | `{tid:N,step_count,call_count,external_call_count,invocation_count,segment_count,first_tick:U?,last_tick:U?,clock_status}`，按 tid |
| `invocations` | `{tid,invocation_id:N?,first_step,last_step,step_count,segment_count,root_count}`，按线程和首次出现排序。首尾仅作定位，同批次可能不连续。无批次证据单独归入空值组 |
| `maps` | `{map_id:U,start:A,end:A,perms,file_offset,path}`，按起址、终址和目录序号。`--address` 取包含该 VA 的映射 |
| `symbols` | `{symbol_id:U,module,name,module_offset:A?,va:A?,size:U?,source}`，按模块、偏移、目录序号。`source=embedded\|symbol_source\|attached`。地址取包含它的已知符号范围，大小未知仅匹配起点 |
| `sections` | KTR 的 `{section_id:U,kind,byte_offset,byte_len,tlv_type:N?,status}`，按文件顺序覆盖 header、records、各 TLV、footer 及未解释区域。未知 TLV 保留类型、位置和长度 |

`invocations` 的 `first_step` 和 `last_step` 都是实际出现的步号，包含两端。`step_count` 累加同批次各根调用的正文步数，不能用首尾跨度替代。`root_count` 计根调用，`segment_count` 计连续记录段，一个根调用可跨多段。索引就绪后，直接从根调用和段起点汇总，无需逐步扫描。

`--module` 使用目录中的精确模块名或路径，`--text` 对路径或符号名作区分大小写的字面子串匹配。解析失败的符号库单独警告。要逐字读取映射文本、未识别 TLV 或无效 UTF-8，按 `sections` 所给位置读取 `bytes`。

- `info --view maps --address` 优先精确定位，带标签地址未命中时再清除最高字节查找映射，命中时返回 `TBI_ADDRESS_MATCH`。
- `info --view symbols` 的 `data.module_count` 统计有符号的模块，`symbol_count` 为应用模块筛选后的符号总数，先于地址和文本过滤。未限定模块时 `module_status=null`，指定模块后为 `available|not_recorded|not_mapped`。已映射但缺符号时返回 `MODULE_SYMBOLS_UNAVAILABLE`，可用 `--so` 附加匹配模块的本地 ELF。
- 旧 ATR 仅保留符号目录时，概览标为 `not_indexed` 并给出 `SYMBOL_SOURCE_REQUIRED`。`--symbol-source original.ktr` 只读补充符号，核对会话、映射和符号目录，归档有符号时还核对条目。不一致报 `SOURCE_MISMATCH`。这项核对不提供原文件内容哈希保证。符号表不含静态镜像，缺少镜像时静态视图仍需 `--so`。

摘要的嵌套字段固定如下。

- `origin={ktr_version:N?,ktr_bytes:U?,origin_check:none|metadata|sha256}`。ATR 的 `source.file_bytes` 表示归档大小，原 KTR 大小单列。
- `index={state:unloaded|ready|rebuilt,revision:string?,rules_version:string}`。`counts={capture_steps,raw_records,non_snapshot_records,snapshots,attached_snapshots,unattached_snapshots,indexed_steps,instruction_steps,threads,maps,symbols}`，各项均为 `U?`。`instruction_steps` 只计 `kind=instruction`，不把纯控制行计入。
- `capture={integrity,result_flags,written_bytes,dropped_snap,meta,accounting,subset}`。`meta={cntfrq,total_steps,dropped_records,atomic_skips,ext_skips,cfg_flags}`，`accounting={produced_bytes,slot_failures,record_errors,loop_breaks,stop_reason}`，`subset={steps,limited,cntfrq,cfg_flags,source_integrity}`。除 `integrity` 外允许按记录能力为空，标志和原因码为 N，频率单位 Hz，正文大小不含头尾。
- `capabilities` 对 `bytes,ktr_raw,sections,steps,invocations,maps,symbols,registers,memory,calls,dynamic_strings,static_strings,cfg,stats,diff,clock,notes,split` 分别给 `{status:available|unavailable|unchecked,reason:string?}`。`unchecked` 可由相应命令按需验证。能力存在允许结果为空。

### 4.2 `decode` — 同一入口读步骤、记录和字节

```text
decode <input> [--view steps] [--tid T] [--start A --end B] [--inv I] [--call C --scope self|inclusive]
decode <input> [--tid T] --step S [--before N] [--after N]
decode <input> [--tid T] --steps S1,S2,S3
decode <input.ktr> --view raw [--start A --end B]
decode <input> --view bytes [--byte-offset U] [--byte-length U] [--chunk-size N]
```

**逻辑步。** 默认 `steps`，`data.unit=step`。不传位置时可遍历所有线程。单点、离散列表、范围三选一，仅 `--step` 和 `--steps` 两种点选形式不再叠加筛选或倒序。`--step` 的上下文默认各 0 步，按线程边界裁剪并返回 `data.window={start,end,clipped_before,clipped_after}`，跨分段时保留标记。`--steps` 接受 1–4096 个步号，按给定顺序返回并保留重复项，增加 `request_index:N`。任一点越界整次请求失败，在 `details` 标出下标。长列表可分批请求。

| 字段组 | 字段与含义 |
| --- | --- |
| 默认紧凑行 | `tid,step,invocation_id:N?,segment_id:U,kind,pc:A,insn:W?,mnemonic:string?,operands:string?,call_id:N?,flags:N,call_target`。`kind=instruction\|control\|unknown`。反汇编失败仍保留机器字 |
| 时间与位置 | `timestamp:U?,cpu:N?,module,module_offset:A?,symbol,symbol_offset:A?,depth:N?,events:string[],raw_index:U?,byte_offset:U?`。时间单位 ticks。`flags` 为逻辑标志，`events` 包括完整寄存器、跳过、返回、循环终止及断点等已解码标志 |
| 寄存器 | `regs_before:{name:A?},deltas:[{name,before:A?,after:A?,confidence}],after_status:known\|partial\|unknown`。按 X0–X28、FP、LR、SP、NZCV 命名。`FP/LR` 对应 X29/X30。未知后态时 `deltas=null`，已知无变化才是空数组 |
| 访存 | `mem:[{access_index:N,kind:read\|write\|snapshot,address:A,size:N,value:A?,confidence,raw_index:U?}]`。索引从 0 开始，按核心的同一步事件顺序。`size` 单位字节，值按实际宽度解释，一条快照可以对应多项 |
| 调用和系统事件 | `call_target:{call_id:N?,va:A?,module,name,external:bool}?,svc:{number:N,name,args:A?[],ret:A?}?`。`call_id` 指当前归属，`call_target.call_id` 指被调用节点。`svc.args` 按 X0–X5 排列 |

`compact` 和 `full` 都返回 `call_target`，无解析目标时为 `null`。显式 `--fields` 仍只返回所选字段及必要定位字段。对于 AArch64 SIMD/FP 的单寄存器、成对、文字池和 AdvSIMD 结构访存，按地址顺序拆成每项至多 8 字节的连续访问。例如一次 16 字节向量写入产生两项。未记录向量值时均为 `value=null`，仍可按地址和访问类型检索。

所有步骤模式支持 `--detail compact|full`，默认 `compact`，`full` 包含表内全部字段。`--fields` 可直接请求任意组内字段，最少保留 `tid,step` 和离散请求下标。寄存器是执行前状态，变化量来自同一连续段的后继证据。单页最后一行也必须按需要读下一行判断，禁止用下一段、下一线程或零值推算。控制记录保留其标志和原始引用，不虚构指令。`REC_GAP` 可能由索引补入，原始标志以 `raw` 为准。

**物理记录。** 仅 KTR，`data={unit:"record",records_start,records_end}`。`--start/--end` 的单位是 `raw_index`。每行按原顺序返回下列字段。可仅投影物理字段而免去逻辑关联的索引开销。

- `raw_index,byte_offset,byte_len,kind:instruction|control|snapshot|unknown,tid,cpu,timestamp,invocation_id,raw_flags:N,pc_raw:A,insn_raw:W,reg_mask:A,reg_count:N,words:A[],record_base64`。`record_base64` 包含记录头和载荷，逐字节保真，`words` 不进行回放补齐。
- `link:Loc?,link_status:direct|attached|unattached|unknown,snapshot:{address:A,byte_len:U}?`。`MEM_SNAP` 的原 PC 字段表示地址，指令字段低 16 位表示字节数。未挂接快照必须单独输出，不能附会给相邻步骤。关联不可判定时保留原记录并给出原因。

**字节块。** `--byte-offset` 默认 0，`--byte-length` 默认从起点到 EOF，`--chunk-size` 默认 4096，取值 1–65536。`data={unit:"byte_chunk",byte_offset,byte_length,file_bytes}`。每行 `{byte_offset,byte_len,bytes_base64}`，最后一块可更短。按原偏移拼接必须与指定文件区间逐字节相等。无须先解析成功。此视图按偏移升序，禁止步骤筛选。

```powershell
cortex --api 1 decode run.ktr --view raw --start 0 --end 2
cortex --api 1 decode run.ktr --view bytes --byte-offset 0 --byte-length 416
cortex --api 1 decode run.atr --tid 42 --step 120 --before 3 --after 2 --detail full
cortex --api 1 decode run.atr --tid 42 --steps 120,5,120 --fields regs_before,deltas,after_status,mem
cortex --api 1 decode run.atr --tid 42 --format jsonl --fields pc,insn > thread-42.jsonl
```

### 4.3 `search` — 以可回查的命中定位证据

```text
search <input> [--tid T] [--start A --end B] [--inv I] [--call C --scope self|inclusive]
               [--view steps|accesses] [--scan-steps U] [条件...]
```

至少指定一个下表条件，或用 `--view accesses` 枚举全部访问。不同条件取交集，仅 `--event` 可重复，其各值取并集。内存条件必须由**同一次访问**满足，寄存器条件与内存条件必须属于同一步。所有比较基于未格式化的值。搜索结果只给定位与证据，大上下文统一通过 `decode` 提取。

| 条件 | 匹配规则 |
| --- | --- |
| `--pc A`、`--pc-end A`、`--insn W` | PC 精确匹配，带终点时为地址范围。指令字精确匹配 |
| `--module PATH`、`--offset A`、`--symbol NAME`、`--target A` | 所属模块、模块内偏移、解析后的符号、调用目标 VA 精确匹配。偏移需指定模块，目标用于定位调用点 |
| `--mnemonic NAME`、`--text TEXT`、`--ignore-case` | 助记符忽略 ASCII 大小写。文本在反汇编、模块、解析后的符号、调用目标名及别名和 SVC 名中作字面子串匹配。开关只对文本做 ASCII 折叠 |
| `--event NAME`、`--svc N` | 事件名可重复。与 `decode.events` 共享 `call,return,branch,svc,memory,snapshot,gap,atomic_skip,loop_break,external_return,control,full_regs,call_return,function_return`。`--svc` 精确匹配系统调用编号 |
| `--reg NAME` 加 `--equals A`、`--changed` 或 `--changed-to A` | 三种比较方式必选其一。检查执行前数值、确认有变化、确认变为目标值。寄存器名大小写不敏感，接受 `X29/X30` |
| `--address A --length U`、`--address-mode auto\|exact`、`--access any\|read\|write\|snapshot`、`--value A`、`--byte B` | 地址区间相交，长度默认 1 且必须大于 0。`any` 包含快照。整值匹配与单字节匹配互斥，后者只检查重叠部分并给出所有匹配偏移 |

默认 `--view steps`，每步一行，`{tid,step,call_id,pc,insn,matched_fields:string[],access_indices:N[],external_writes:Boundary[],confidence}`。`accesses` 每次访问一行，`{tid,step,call_id,pc,access_index:N?,kind,address,size:N?,value,byte_offsets:N[],external_write:Boundary?,confidence}`。按 `(tid,step,access_index)` 排序，步视图忽略最后一项。相同步号的多次访问不能漏页或串页。只搜索位置或类型时也能命中值未知的访问。

指定 `--address` 和 `--access write` 时还检查已返回的常见外部写函数。`--observed-only` 可排除这类推断。`Boundary={call_id:N,function,address:A,byte_len:U}` 描述整个潜在写区间。`steps` 行只把实际观测列入 `access_indices`。`accesses` 行在返回边界的实际访存之前列出 `kind=external_write,confidence=inferred` 的记录，`access_index,size,value` 均为 `null`，长度见 `external_write.byte_len`。倒序时整体反序。按值或字节筛选时，推断写入不算匹配，缺失证据计入 `unknown_steps`。`--event memory` 仍按指令的实际访存记录判断。

`data={unit:step|access,unknown_steps:U,scan_start:Loc?,scan_end:Loc?,checked_steps:U,skipped_steps:U,search_index,address_index,cidx}`。

- `page.scanned = checked_steps + skipped_steps`。前者统计逐步检查的候选，后者统计用索引排除的步骤。`scan_start` 和 `scan_end` 是本页推进的首末位置，含被跳过的块。没有推进新步骤时两者均为空。未知值不满足值比较，`unknown_steps` 统计本页因缺证据而无法判定的步骤。同一步的访问跨页时仅在首次检查时计数。
- `--scan-steps` 限制 `checked_steps`，须为正，默认 1000000。索引能直接排除的步不占该预算，因此 `page.scanned` 可能更大。要限定覆盖范围，请指定 `--tid --start --end`。预算耗尽可能得到空的非终页，继续使用 `next_cursor`。只有 `complete=true` 才表示范围已查完。
- `search_index` 表示整体使用状态。长度不超过 65536 字节的地址过滤使用内建目录时，`address_index=used`、`search_index=used`。未用目录时 `address_index=unused`，整体状态跟随 `cidx`。`cidx` 独立返回 `used|missing|invalid|unused`。
- `.cidx` v2 支持精确 PC、指令字、寄存器前值、变化和变化后的值、内存整值和单字节、系统调用号和事件。多事件取并集，再与其他条件取交集。旧 v1 可复用 PC、指令字和寄存器变化相关列。缺少可用列时按剩余条件筛块或逐步扫描。文本和 PC 范围仍需逐步核对。
- 每块至多 1024 步。位图和布隆过滤器仅排除确定不匹配的块，保留后态未知的边界和缺值访问，进入候选的记录逐步核对，命中行与顺扫保持相同的证据和顺序。是否有索引可改变分页边界，游标始终指向逻辑位置。

```powershell
cortex --api 1 search run.atr --tid 42 --call 8 --scope self --event branch
cortex --api 1 search run.atr --tid 42 --view accesses --address 0x72001000 --length 16 --access write --direction desc
cortex --api 1 search run.atr --tid 42 --reg X0 --changed-to 0x0 --scan-steps 50000
```

### 4.4 `memory` — 指定时点的已知字节

```text
memory <input> [--tid T] --step S --address A --length U [--address-mode auto|exact] [--at before|after] [--encoding base64|hex|ascii|coverage]
memory <input> --view static --module PATH --offset A --length U [--so PATH] [--encoding base64|hex|ascii|coverage]
```

默认 `--view trace --at after`。`before` 只采用本线程本段中步号小于 S 的证据，`after` 包含 S。快照与读写按记录事件解释，`after` 表示截至该步的最后已知值，不能推断整个进程在该时刻的精确内存。相互冲突且顺序未知的证据将对应字节标为未知。后来的未知写入使被覆盖的旧值失效，不跨断点、线程或未记录区间补值。静态视图只读指定模块的镜像，禁止静默用 SO 字节填补动态空洞。

- `data={unit:"span",view,address_space:va|module_offset,start:A,length:U,segment_id:U?,at:before|after|null,encoding:base64|hex|ascii|coverage}`。长度必须大于 0，区间终点不能溢出。
- 动态视图默认 `auto`。传入顶字节为零的地址时，先在指定线程、连续段和查询时点内检查整个请求区间。精确观测优先，缺少精确观测且只有一种标签时采用该标签，返回 `TBI_ADDRESS_MATCH`。多个候选时整段标为未知，`reason=ambiguous_tag`，返回 `AMBIGUOUS_ADDRESS_TAG`，可用明确的带标签地址重查。带标签的动态查询只匹配该标签。
- 动态视图返回 `data.address_match=exact|none|tbi|ambiguous`、`data.candidate_tags:B[]`。每行 `address` 保留请求坐标，`observed_address:A?` 标出观测坐标。`search` 和 `strings --view dynamic` 按地址筛选时，`auto` 下无标签地址匹配所有标签，返回原始地址。用 `--address-mode exact` 可关闭上述折叠。
- 每行 `{address:A,byte_len:U,bytes_base64:Bytes?,known:bool,source:Loc?,access_index:N?,kind:read|write|snapshot|static|unknown,confidence,reason:string?,stale:bool,stale_since:Loc?,stale_call_id:N?,stale_function:string?}`。地址递增，证据、可用性或过期状态变化时分行，每段最多 4096 字节。静态行的 `address` 表示模块偏移。
- 默认 `base64`。`hex` 额外返回 `bytes_hex:string?`，小写连续十六进制，无 `0x` 前缀。`ascii` 额外返回 `bytes_ascii:string?`，仅原样保留 `0x20–0x7e`，其余字节显示为 `.`。显式 `--fields` 时只返回 `address` 和所选字段。选择 `bytes_hex` 或 `bytes_ascii` 可推断编码，两者互斥且须与显式编码一致。
- `--encoding coverage` 仅输出范围与证据状态，无字节字段。可配合 `--format jsonl` 分页记录大范围中的已知、缺失与过期区间。禁止同时指定 `bytes_*` 字段。`memory` 也接受 `--format hex|ascii|base64|coverage` 作为编码简写，与显式 `--encoding` 冲突时报错。
- 未知值的读取保留最近证据。未知写入将实际覆盖区间标为 `known=false,kind=write,reason=unknown_write`，保留写入位置，后续观测可恢复。原子指令先读后写时以写入值作为执行后状态。
- 未知段保留长度，`known=false`，所有已选字节字段为 `null`。所有页区间无重叠、无遗漏，长度之和等于请求长度。`source` 指向最后一条证据，历史访问通过 `search --view accesses` 读取。

若最后一次观测后，同段中已返回的外部调用（如 `memcpy`、`read`）可能覆盖该范围，保留原字节和来源，标记 `known=true,stale=true,confidence="inferred",reason="external_write"`。`stale_since` 指向最早一次可能覆盖该段的返回步，`stale_call_id` 和 `stale_function` 标识该调用。该页的 `STALE_MEMORY` 警告给出过期字节数 `count` 和最早位置 `first`。新证据取代旧值。其余行 `stale=false`，三个过期定位字段均为 `null`。此检查只覆盖能从调用信息推断写入范围的函数。

以下是 `--encoding hex` 的 `items`。前 4 字节可能已过期，后 2 字节尚未记录。

```json
[
  {"address":"0x0000000072001000","byte_len":"4","bytes_base64":"AQIDBA==","bytes_hex":"01020304","known":true,"source":{"tid":42,"step":"116"},"access_index":0,"kind":"snapshot","confidence":"inferred","reason":"external_write","stale":true,"stale_since":{"tid":42,"step":"119"},"stale_call_id":8,"stale_function":"memcpy"},
  {"address":"0x0000000072001004","byte_len":"2","bytes_base64":null,"bytes_hex":null,"known":false,"source":null,"access_index":null,"kind":"unknown","confidence":"unknown","reason":"not_recorded","stale":false,"stale_since":null,"stale_call_id":null,"stale_function":null}
]
```

### 4.5 `calls` — 调用实例与调用树

```text
calls <input> [--view list] [--tid T] [--start A --end B] [--inv I]
              [--target A] [--module PATH] [--name TEXT] [--external yes|no] [--max-depth N]
calls <input> [--tid T] --call C [--view node|ancestors|children|subtree]
calls <input> [--tid T] --step S [--view node|ancestors]
```

默认 `list` 返回全部节点，包括根、递归、重复、外部及无正文的节点。`--call` 或 `--step` 默认 `node`，后者取当前步所属调用。`ancestors` 从根到所选节点，包含自身。`children` 仅直接子节点，`subtree` 包含自身及全部后代。关系视图找不到目标时报错，叶节点的子列表为空。`list` 支持范围相交、目标 VA、精确模块、原始名或别名子串、是否外部、最大绝对深度筛选。范围与调用点或正文相交即保留，无正文按调用点判断。按 `(tid,call_id)` 的树序排列，祖先按深度。

| 字段 | 数据 |
| --- | --- |
| 身份和关系 | `tid,call_id,parent_id:N?,invocation_id:N?,depth:N,external:bool,child_count:U`。根的 `parent_id=null` |
| 位置和名称 | `target_va:A,module,target_offset:A?,name,alias:string?,callsite_step:U?,body_start,body_end,return_step:U?`。别名不覆盖原始名称 |
| 工作量 | `self_steps,total_steps,selected_self_steps,selected_total_steps,clipped:bool`。前两者为完整节点，后两者按选区裁剪。正文为空时步数为零 |
| 证据 | `args:A?[],ret_val:A?,return_status:confirmed\|unconfirmed\|external\|unknown,body_confidence`。`args` 按 X0–X7 顺序固定返回八项，取调用点执行前状态，根节点取入口步。ATR v5 目录保留前四项，其余参数按需从调用点寄存器页恢复。未记录返回值时不能填零 |

名称映射支持两种输入。JSON 为对象数组，每项用 `{"address":"0x1020","name":"Example"}` 或 `{"module":"demo.so","offset":"0x20","name":"Example"}`。字符串地址与偏移按十六进制解析，JSON 整数按数值解析。文本 `.sym` 每行用 `1020 Example` 或 `demo.so+0x20 Example`，以空白分隔，支持 `#` 开头的整行说明。名称最长 256 字节，拒绝重复地址、未知模块和地址溢出。文件上限 64 MiB。

映射按入口地址精确匹配，优先级依次为本次映射、归档别名、解析名称。`decode` 的 `symbol` 和 `call_target.name`、`search` 的名称检索、`stats` 中的函数名称使用该优先级。`calls.name` 保留原名，`calls.alias` 显示有效别名。映射不改变 `notes` 和 `info --view symbols` 的原始数据，也不参与外部写入推断。

`data.unit=call`。所有视图均返回列表，`node` 恰好一项。`--limit N` 是 `--page-size N` 的别名，默认 100，范围 1–4096。两者同时指定报 `INVALID_ARGUMENT`。`--limit` 只限制每页行数，`jsonl` 仍会读到尾页。按目标汇总调用者和被调用者的数量见 `stats`。定位某一次执行后直接把 `tid,call_id` 传给 `decode`、`search`、`cfg` 或 `diff`。

### 4.6 `strings` — 动态历史与静态目录

```text
strings <input> [--view dynamic] [--tid T] [--address A [--address-mode auto|exact]] [--text TEXT] [--min-chars N]
strings <input> --view static [--fallback observed] [--module PATH] [--so PATH] [--text TEXT] [--min-chars N]
```

按核心的可打印 UTF-8 规则提取，最少 4 个字符，`--min-chars` 只能进一步提高阈值。`--text` 区分大小写，`--address` 匹配动态起始地址。`data={unit:"string",view,encoding:"utf-8",granularity:history|static|observed_readonly}`。

- 动态行 `{string_id:U,tid,address:A,text,byte_len,first_step,last_step,occurrences,until:U?,confidence}`。按 `(tid,first_step,address,string_id)` 排序。合并键按核心保留的历史记录确定，`occurrences` 为观察到的出现次数，`until` 为最后一次已知失效边界，空值表示未观察到终止。不能将首末步之间视为一直存在，也不能通过汇总伪造每次出现的时间点。
- 若目标没有静态镜像，默认仍返回 `CAPABILITY_UNAVAILABLE`。显式指定 `--fallback observed` 后，只从动态历史筛出完整位于可读、不可写文件映射内的条目。结果带 `OBSERVED_STRINGS` 警告并标明 `granularity=observed_readonly`，增加 `tid,address,first_step,last_step,confidence`，按线程、地址、首次步号排列。映射权限来自记录时的目录，无法证明文件原始内容或未观测范围。
- 静态行 `{string_id:U,module,module_offset:A,text,byte_len}`，按模块、偏移、ID 排序。不带执行次数或线程。动态历史与静态镜像分开请求。需要核实某次变化时按地址查 `search`，再读 `memory` 或 `decode`。任意二进制内容仍可经 `bytes` 访问。

<a id="analysis"></a>

## 5. 进阶分析

### 5.1 `cfg` — 动态控制流

```text
cfg <input> [--tid T] --call C [--scope self|inclusive] [--scan-steps U] [--view sites|blocks|edges|loops]
cfg <input> [--tid T] --call C [--scope self|inclusive] [--scan-steps U] --view sites --block U
cfg <input> [--tid T] --call C [--scope self|inclusive] [--scan-steps U] --view blocks --loop U
```

限定一次调用，默认 `--view blocks --scope inclusive`，扫描全部正文。`--scan-steps U` 取所选范围内前 U 个逻辑步建图，U 必须为正。`self` 保留对子函数的调用点，跳过其正文且不扣减预算。函数返回和循环中断的控制行占用预算，计入 `excluded_boundaries`，不产生位置。

每页 `data={unit,tid,call_id,scope,scanned_steps:U,total_steps:U,truncated:bool,site_count,block_count,edge_count,loop_count,excluded_boundaries}`。`total_steps` 是该作用域的完整步数，`scanned_steps` 是实际参与扫描的步数，等于全部位置的 `hits` 之和加 `excluded_boundaries`。图内计数均在 `--block/--loop` 筛选前计算。图内 ID 在来源、调用、作用域、扫描前缀和算法版本一致时固定。

`scanned_steps < total_steps` 时每页均有 `truncated=true` 和 `CFG_TRUNCATED` 警告，`count` 为省略的步数，`first` 指向首个未扫描的逻辑步。翻页只遍历这张图，`page.complete=true` 也可能只读完了前缀图。扩大或取消上限须去掉游标重新查询。

| 视图 | 每行返回 |
| --- | --- |
| `sites` | `{site_id:U,block_id:U,pc:A,insn:W,mnemonic,operands,first_step,last_step,hits}`，同 PC 不同指令字分开。`--block` 取得块内成员 |
| `blocks` | `{block_id:U,entry_site:U,exit_site:U,site_count,entry_hits,first_step,last_step,in_degree,out_degree}`。`--loop` 取循环成员 |
| `edges` | `{edge_id:U,from_site:U,to_site:U,from_block:U,to_block:U,kind,resumed:bool,hits,first_from_step,first_to_step,timed_hits,ticks:U?}`，包括块内边。`kind=fallthrough\|branch\|call\|return\|resume\|unknown` |
| `loops` | `{loop_id:U,header_block:U,latch_block:U,block_count,back_edge_hits,first_step,last_step,confidence}`，每条满足支配条件的回边一行 |

只描述实际观察到的控制流。段首、终止事件和确定的断点切断连边。过滤掉被调函数后恢复执行的边单独标 `resumed=true`，与普通边分开计数，不能将中间被省略的执行计入边耗时。按 `(from_site,to_site,resumed)` 聚合，`ticks` 只累加时间有效的直接转移，没有有效样本则为空。

块为观测图内最大直线序列，在入口、分支目标、分叉、汇合、调用、返回、恢复和不连续处切分。循环采用自然循环，头块须支配回边源块。仅地址减小不足以认定循环，回边命中数也不等于精确迭代次数。空正文返回空图和 `EMPTY_BODY` 警告。已有 GUI 中的块和循环算法应与 CLI 共用定义或等价对照，无需启动 GUI。

### 5.2 `stats` — 工作量、调用关系和时间分布

```text
stats <input> [--group function|module|thread|stack|pc|mnemonic] [--tid T] [--start A --end B]
stats <input> --group instances|callers|callees --target A [--tid T] [--start A --end B]
stats <input> --group timeline [--tid T] [--start A --end B] [--axis step|time] [--bins N]
```

默认按 `function`。`data={unit,group,selected_steps,selected_calls,thread_count}`。区间只用于单线程，未给线程则在各线程内分别计算后合并。全局统计不受分页影响。默认按主要计数降序、分组键升序，位置以 `(tid,step)` 打破平局。

| 分组 | 主要计数与每行数据 |
| --- | --- |
| `function/module/thread` | 主计数 `self_steps`。`{key,name,module,first:CallRef,calls,self_steps,inclusive_steps,min_self,median_self:D,p95_self,max_self,mean_self:D,self_ratio:D?}`。键分别为本日志 `target_va:A`、模块标识、`tid:N` |
| `stack` | 主计数 `inclusive_steps`。`{frame_id:U,parent_frame_id:U?,tid,target_va,name,depth,calls,self_steps,inclusive_steps,first:CallRef}`。同一父路径下合并相同目标，可重建火焰图 |
| `pc/mnemonic` | 主计数 `hits`。`{key,hits,first:Loc,last:Loc,ratio:D?}`。键为 `{pc:A,insn:W}` 或规范助记符，未知项单独分组，分母为选中指令行数 |
| `instances` | 主计数 `inclusive_steps`。`{tid,call_id,callsite_step,body_start,self_steps,inclusive_steps,child_calls,clipped,high:bool?}`。`data` 增加 `histogram:[{lower,upper:U?,count}],eligible_count,outlier_above:U?` |
| `callers/callees` | 主计数 `steps`。`{target_va,module,name,first:CallRef,calls,steps}`。按焦点函数的直接父目标或直接子目标聚合。步数取该关联中被调用一方在选区内的正文覆盖量 |
| `timeline` | 按 `bin_index:N` 升序。`{bin_index,start,end,steps,first_tick:U?,last_tick:U?,calls,memory_steps,max_depth:N,boundaries,gap:bool?}`。`data` 增加 `axis,bins:N,ticks:U?,cntfrq:U?,clock_status` |

统计口径固定如下。

- 计数包含与选区相交的调用节点，含根和零步实例。`self_steps` 只计归属自身的步骤。`inclusive_steps` 按同组、同线程取正文区间并集，再跨线程相加。递归不重复累计，同一行的包含量不能直接与其他组相加求总步数。`self_ratio=self_steps/selected_steps`。
- 每次调用取选区裁剪后的自身步数作为样本。中位数取中间两值的平均，P95 取升序第 `ceil(0.95*n)` 项，从 1 计。步数不换算成 CPU 耗时。
- `instances` 的直方图按包含步数分为 `[0,1),[1,2),[2,4),...`。仅用未裁剪且包含步数大于 0 的实例估算高值。样本少于 4 个则阈值和标记为空。否则升序零基取 `Q1=v[floor(n/4)]`、`Q3=v[floor(3*n/4)]`，阈值为 `Q3+floor(1.5*(Q3-Q1))`。合格实例严格超过阈值时 `high=true`，不合格实例为 `null`。
- 时间线要求非空区间，默认 `axis=step,bins=128`。桶数范围 1–1024，实际桶数不超过选中步数。步轴按等份向下取整切分。时间轴按首末 tick 等份切分，等于内部边界的步骤归后桶，末桶包括末步。允许相同时间戳和空桶。每桶仍返回原始步范围，所有桶的 `steps` 之和等于选区步数。
- `calls` 在时间桶内只数非根调用点，`memory_steps` 数含任意访存事件的行，`boundaries` 数记录分段位置，`gap` 表示存在不连续标志，未扫描则为空。`--axis time` 必须在本请求自行验证时钟，时间缺失、逆序或零跨度报 `INVALID_CLOCK`。不能要求调用者先在另一个进程执行 `check`。ticks 间隔可能包含调度等影响。 `clock_status=unchecked|usable|invalid|unavailable` 在 `info` 和 `stats` 中含义一致，分别表示未检查、时钟可用、已查出异常和无时钟数据。

### 5.3 `diff` — 路径和函数差异

```text
diff <left> [--other <right>] --mode path [--left-tid T] [--right-tid T]
     [--left-start A --left-end B | --left-call C] [--right-start A --right-end B | --right-call C]
     [--scope self|inclusive] [--include-code]
diff <left> [--other <right>] --mode profile [--left-tid T] [--right-tid T] [--include-unchanged]
```

省略 `--other` 时比较同一份日志。每侧输入只有一个线程时可省略该侧线程号，存在多个线程时须指定对应的 `--left-tid` 或 `--right-tid`。`path` 两侧各自选择整线程、非空步范围或一次调用。调用选择展开为正文，`--scope` 作用于所有按调用选择的侧，默认 `inclusive`。空正文报 `OUT_OF_RANGE` 并返回调用位置。`profile` 的 v1 范围为两个完整线程，拒绝范围、调用和路径专用参数。`scope.left`、`scope.right` 分别回显实际输入选区，`source` 为左侧，`data.right_source` 为右侧。

**路径。** 两侧从选定起点按执行顺序逐对前进，在第一个差异、证据边界或任一侧结束时停止。不尝试跳过差异重新对齐。`matched` 只计已经匹配的逻辑行。`previous` 为最后一对匹配行，零匹配为空。`at` 为停止处两侧的 `Site?`，已结束一侧为空。`equal` 时两侧均为空。`--include-code` 额外比较指令字，默认不比较。相同路径不保证寄存器、访存、参数、返回值或时间相同。

| `reason` | 判定与处理 |
| --- | --- |
| `boundary`、`unmapped` | 控制标志或采集批次切换无法对应、遇不连续、调用证据缺失，或跨源地址无法映射。`result=unknown,confidence=unknown`，不声称产生了真实分歧 |
| `path`、`context`、`instruction`、`call_target` | 当前地址、调用上下文、指令字、调用目标不同。按此顺序判定，`result=different` |
| `left_end`、`right_end` | 已匹配共同前缀，一侧先结束，`result=different`。需要结合采集状态区分截断与执行长度变化 |
| `equal` | 两侧同时结束且规则内无差异，`result=equal` |

先判断证据边界，再比较有效指令。相同来源可按 VA 比较。跨源使用映射路径与 `pc-map.start+map.file_offset`，无映射时仅在已知主模块范围内使用模块名和相对偏移。返回 `match_basis=va|image_offset|mixed|unknown`。符号名、别名和不同日志的调用 ID 不作为匹配键。路径与偏移匹配只能推断同一位置，无法证明两个模块的构建版本一致。跨源定位结论最多为 `inferred`，直接观测的机器字差异可标 `observed`。

`context` 比较从各自选区的起始调用到当前节点的相对调用路径。按调用选区从所选节点开始，按步范围从首步所在节点开始。将每层目标地址按上述规则归一化，逐层比较目标序列和相对进退栈事件。离开起始调用后按相对返回层数和后续进入的目标继续比较。两侧的绝对深度、`call_id` 和 `invocation_id` 数值可以不同。仅一侧切换采集批次、栈证据缺失或返回无法确认时以 `boundary` 停止，不能按名称猜测。

```powershell
cortex --api 1 diff a.atr --other b.atr --mode path --left-tid 42 --right-tid 65 --left-start 30 --left-end 90 --right-start 20 --right-end 80 --include-code
cortex --api 1 diff a.atr --other b.atr --mode profile --left-tid 42 --right-tid 65 --format jsonl
```

下面为路径模式单值 `data` 示例。调用方可直接以两侧的 `tid,step` 请求 `decode --before 5 --after 5`，取得差异前后现场。

```json
{
  "right_source": {"kind":"atr","version":5,"source_id":"s2","trace_id":"t2","identity_basis":"metadata","file_bytes":"9100"},
  "result": "different", "reason": "instruction", "confidence": "observed",
  "match_basis": "image_offset", "include_code": true, "matched": "0", "previous": null,
  "at": {
    "left": {"tid":42,"step":"30","call_id":8,"pc":"0x0000000071001010","module":"demo.so","module_offset":"0x0000000000001010","symbol":null,"insn":"0xd503201f","mnemonic":"nop","operands":""},
    "right": {"tid":65,"step":"20","call_id":6,"pc":"0x0000000072001010","module":"demo.so","module_offset":"0x0000000000001010","symbol":null,"insn":"0xd503203f","mnemonic":"yield","operands":""}
  }
}
```

**函数差异。** `data={right_source,unit:"function_delta",changed,unchanged,unmatched}`，三类互斥。按两侧函数目标键的并集计算，默认省略 `unchanged`。每行 `{key,match_basis,confidence,status,left,right,delta}`。

- `key={module:string?,offset:A?,va:A?,side:left|right|null}`。同源按 VA，跨源按模块和偏移。无法定位的目标按侧分离，`status=unmatched`，也计入输出。不得把两个未映射的相同数值地址当成同一函数。
- 两侧是 `{name,calls,self_steps,child_calls,first:CallRef}` 或 `null`。`child_calls` 只计直接子调用。可匹配的单侧存在项标 `left_only|right_only`，计入 `changed`，缺侧按零计算差值，仍保留该侧对象为空。双方都存在时按三项计数判 `changed|unchanged`。
- `delta={calls:I,self_steps:I,child_calls:I}`，方向固定为右减左。不可匹配项 `delta=null`。按三项绝对差值以自身步数、调用数、直接子调用数为序降序排列，再按键升序。不可匹配项排最后。禁止在分页前截取前 100 项。

### 5.4 `check` — 完整性和证据诊断

```text
check <input> [--level quick|full] [--view summary|issues] [--tid T] [--kind NAME]
```

默认 `quick,summary`。快速检查核对文件结构、现有计数、采集状态和可用索引元数据，不强制扫描全部步骤。`full` 扫描可用的全部记录或归档页、线程步骤、分段、调用边界和时钟。`--tid` 只限制线程级检查，文件级问题仍然保留。ATR 检查仅覆盖归档中保留的数据，无法核实原文件正文的检查列为 `unavailable`。

- 两个视图的 `data={level,verdict,coverage,capture_integrity,counts,checks,first_problem}`。`verdict=pass|warning|fail|unknown`。`coverage={file,records,steps,calls,clock}` 各项为 `complete|partial|not_scanned|unavailable`。`counts` 沿用 `info`。`checks` 是按类别命名的 `{status,count:U?,first:Loc?,byte_offset:U?}` 字典，`status=pass|warning|fail|not_scanned|unavailable`。`first_problem` 为第一条问题或空。
- `summary` 为单值。`issues` 每行 `{issue_id:U,kind,severity:info|warning|error,tid:N?,step:U?,call_id:N?,raw_index:U?,byte_offset:U?,expected,actual,confidence,message}`。`expected,actual` 为可空字符串，数字按统一规则格式化。按类别、文件偏移、线程、步号和子序号稳定排序，空值排最后。`--kind` 限制问题列表，不改变分类总数。每类可独立读完，不能只返回各类前 100 项。
- 结构检查包括 `header,record_layout,trailer,archive_page,symbol_parse,accounting,subset`。线程检查包括 `segment_boundary,discontinuity,unfinished_call,missing_tick,reversed_tick`。记录检查包括 `unattached_snapshot,step_count_mismatch`，后者指索引内部不守恒，不能用采集声明步数和索引步数直接相减判错。
- 采集丢弃、快照丢弃、槽位失败、记录错误、跳过、循环上限和停止原因分别报告原始值。只有同口径计数才能核对。分段是定位信息，`gap` 由不连续证据判定，未确认返回只说明缺少退出证据。时钟未扫描时异常数为空，已扫描且无异常才为零。缺失或为零的 tick 单列，逆序与相等区分。
- `verdict` 以已执行检查中最严重的结论为准，错误优先于警告。没有有效证据为 `unknown`，其余无问题为 `pass`。`pass` 只覆盖已执行项。无法继续解析但能形成诊断时返回 `ok=true,verdict=fail`，`coverage` 标明未完成部分，报告最早损坏位置。无法打开输入或检查本身失败才返回命令错误。

<a id="files"></a>

## 6. 文件、会话与协议发现

### 6.1 `index` — 显式创建归档或检索索引

```text
index <input.ktr|legacy.atr> --out <new.atr> [--so PATH]
index <input.atr> --accelerate
```

**创建归档。** `--out` 生成新 ATR v5。旧 ATR 重建需附带可核对的原 KTR，保留可读取且能重新定位的批注，无法迁移时报告具体问题，禁止无提示丢失。附加 SO 的持久化能力通过回执声明。无需修改 KTR 或 Kernel/User 端。

从 KTR 新建的 ATR v5 带有访存规则标记。读取缺少标记且含向量访存的旧归档时，按页恢复访存。首次依赖地址目录的查询可能需要重扫对应线程，首次动态字符串查询也可能重扫日志。结果仅在当前进程缓存，批量分析建议复用 `batch`。旧文件保持不变。新建检索索引的版本为 2。

ATR v5 通过可选的 `ATRGRAPH` 扩展保存已解析的内嵌符号。附加的主模块 SO 与日志中的模块同名时还可保存函数、PLT 和静态镜像。旧读者可跳过扩展。回执 `embedded_symbols:U` 只计 KTR 内嵌符号。旧归档可在查询时指定 `--symbol-source`，也可从原 KTR 重新生成新归档。

单值 `data={path,archive_version:N,file_bytes,origin_source_id,origin_check,rebuilt:bool,thread_count,indexed_steps,call_count,embedded_symbols:U,notes_revision:U?,attachments,verified:bool,committed:bool}`。`attachments` 每项为 `{path,status:stored|session_only|unavailable,reason:string?}`。先在目标目录写临时文件，完成校验和关闭后重新打开，核对版本、线程、步数、调用计数和采集状态，最后无覆盖提交。已存在、同路径或经别名指向输入的目标必须拒绝。失败或取消清理本次临时文件，不损坏旧文件。

**建立检索索引。** `--accelerate` 只接受已有的 ATR v5，与 `--out` 和 `--so` 互斥。显式读取完整归档，在同目录创建 `<input.atr>.cidx`。回执为 `data={kind:"search",path,version:N,file_bytes:U,origin_source_id,indexed_steps:U,blocks:U,verified:bool,committed:bool}`。先写临时文件并校验，再无覆盖提交。只读命令自动发现该文件，不会自行创建、覆盖或修复它。

检索索引含分块位图，以及能完整存下的概览、线程、批次和全局模块与线程统计。无额外 SO、查询条件匹配且对应表完整时，可直接分页或投影。静态镜像缺失时也可直接报告。其他查询仍按需打开归档，连续分析优先使用 `batch`。摘要目录上限 4 MiB，单表最多 4096 行。索引包含源文件的派生信息，按原日志同等保护。

索引版本独立于 ATR。按 `source_id` 绑定路径和文件元数据，校验摘要及查询所读的位图列。源文件移动、替换或保存批注后，失效的旁文件不再参与筛选。需要重建时，先移走旧的 `.cidx` 再执行 `--accelerate`。移除该文件不影响原始记录。校验不能替代对源文件的完整检查。

### 6.2 `batch` — 复用只读索引

```text
batch [<input>] [--stdin] [--other <input>] [--symbol-source <original.ktr>] [--symbol-map PATH] [--so PATH]
```

`--stdin` 可省略。主日志可在命令行指定，也可由首个成功的非 `schema` 请求用 `args.input` 绑定。未绑定且缺少路径时报 `SOURCE_REQUIRED`，绑定后可省略路径或重复同一文件，其他文件报 `SOURCE_MISMATCH`。在一个前台进程中固定主输入和附加文件，复用读取器、只读索引及分析缓存。stdin 接收 UTF-8 JSONL，支持 LF 和 CRLF，每行开头可带一个 UTF-8 BOM。跳过空行和只有 ASCII 空白的行，不产生响应。其余行按输入顺序逐一返回并立即刷新 stdout。等待下一行时无需关闭 stdin，不监听端口，也不启动常驻服务。

Windows PowerShell 5.1 传递中文等非 ASCII 请求时，可在局部作用域设置管道编码，避免字符在到达 CLI 前丢失。下例兼容有 BOM 和无 BOM 的 UTF-8 文件。

```powershell
& {
    $OutputEncoding = [System.Text.UTF8Encoding]::new($false)
    Get-Content -LiteralPath .\in.jsonl -Encoding UTF8 -Raw | .\cortex.exe --api 1 batch .\run.atr
}
```

```jsonl
{"id":"q1","command":"info","args":{"view":"threads","page_size":20}}
{"id":"q2","command":"decode","args":{"tid":42,"steps":[120,"5",120],"fields":["pc","insn"]}}
{"id":"q3","command":"search","args":{"tid":42,"event":["branch"],"start":"0","end":"200","page_size":4}}
{"id":"q4","command":"diff","args":{"mode":"path","left_tid":42,"left_call":8,"right_tid":42,"right_call":19}}
{"id":"q5","command":"memory","args":{"tid":42,"step":120,"address":"0x72001000","length":16,"encoding":"hex"}}
{"id":"q6","command":"diff","args":{"mode":"path","other":".\\other.ktr","left_end":256,"right_end":256}}
```

- 每个请求是 `{id:string,command:string,args:object}`，`id` 为 1–128 字节的非空标识，由调用方确保可区分。单行上限 1 MiB，计入空白，扣除行首 BOM 和换行符。格式错误或超长行消费到换行后返回 `INVALID_REQUEST`，无法提取 ID 时为 `null`。后续请求照常处理。
- `args` 把选项名去掉 `--` 并将连字符改为下划线。布尔开关用 JSON 布尔值，重复选项和逗号列表用数组。`calls` 的 `limit` 与 `page_size` 二选一。未声明的键被拒绝。
- `tid`、`page_size` 等 N 参数使用 JSON 整数。U 参数可用十进制字符串或非负 JSON 整数，`steps` 数组可混用，仍须满足各字段范围。超过 `2^53−1` 建议用字符串避免客户端舍入。短十六进制串按第 3.2 节补齐。参数先规范化，再回显和校验游标。
- 允许 `info,decode,search,memory,calls,strings,cfg,stats,diff,check,schema,notes`。允许传 `args.format="json"` 及 `memory` 的编码简写。禁止批内自动跟页、切换已绑定的主输入、附加文件或 API 版本，禁止写文件或递归 `batch`。
- `diff` 默认与主输入自身比较。`args.other` 可为当前请求指定只读右侧路径，相对路径按进程工作目录解析。未绑定时可切换右侧文件并复用最近一次打开的索引。若启动时已绑定 `--other`，`args.other` 必须指向同一文件，否则报 `SOURCE_MISMATCH`。也可用 `args.use_other=true` 选择启动绑定，未绑定则报 `SOURCE_REQUIRED`。两个选项互斥。
- 每个请求只返回一个第 3 节的完整 JSON 页，回显 `id`。继续读取时发新请求，复制原参数并携带 `args.cursor`。参数和游标不隐式沿用，失败项不会改变后续选择。缓存须按日志、选区和相关修订区分。源文件变化后拒绝混用，返回 `SOURCE_CHANGED`，由调用方重新打开进程。
- 正常 EOF 结束，无额外摘要行。全部成功退出 0，有单项失败退出 7。启动时无法绑定文件返回一个 `id=null` 的错误页并以对应错误码退出。中途管道中断、取消或全局错误优先使用具体退出码。

### 6.3 `schema` — 机器可读的接口目录

```text
schema
schema --command <name> [--part args|result|errors]
```

无需日志。无参数时 `data={api_version:N,program_version,default_format,commands,types,limits,exit_codes}`。`commands` 为 `{name,summary,input_kinds:string[],views:string[],batch:bool,writes:bool,paged:bool}[]`。`types` 给出坐标、数值、地址、缺失值和通用对象规则。`limits` 给出默认值、上下界和单位。

指定命令时 `data={command,api_version,args,result,errors,examples}`，可用 `--part` 只取对应部分和版本、命令名。`args` 是批处理同形参数对象的 JSON Schema，另以 `x-cli` 标明位置参数、开关、可重复项、默认值、互斥项、命令行到 JSON 的映射和适用视图。`x-thread-selection` 与 `x-cli.views` 中的 `thread_selection` 说明各视图的线程选择规则。`result` 是完整页信封及各视图 `data/items` 的 JSON Schema，包含必填定位字段、投影、成功与失败分支。`errors` 枚举代码、退出码、条件和可重试性。`examples` 给出最小输入和匹配的输出。

使用 JSON Schema Draft 2020-12，引用通过本对象的 `$defs` 解析，不依赖网络。`schema` 表达当前可执行文件已实现的协议，`info.capabilities` 表达当前输入具备的数据。每种视图的 Schema 都要用 `x-required-fields` 标出投影后仍须保留的键。参数解析、帮助、序列化和 Schema 必须共享枚举与约束。v1 允许增加可选字段，消费者应忽略未知输出字段。更改默认排序、坐标、数值编码、既有字段含义或删改字段须升级 API 主版本。

### 6.4 `notes` — 读取用户批注

```text
notes <input.atr> [--view marks] [--tid T] [--start A --end B] [--bookmarked] [--text TEXT]
notes <input.atr> --view aliases [--module PATH] [--text TEXT]
```

`data={unit,revision:U}`。`marks` 按 `(tid,step)` 返回 `{tid,step,call_id,bookmark:bool,note}`，`--bookmarked` 只保留书签。`aliases` 按 `(module,relative,address)` 返回 `{module,relative:bool,address:A,name,original_name:string?}`。`relative=true` 表示模块偏移。`--text` 在批注或别名中作区分大小写的字面子串匹配。修订变化使相关游标失效。

`info` 的 `data.capabilities.notes.status` 与 `notes` 按同一输入判断。可读 ATR 为 `available`，没有批注时返回 `ok=true,items=[]`，从未编辑时 `revision="0"`。KTR 为 `unavailable`，即使旁边有同名 ATR，查询仍报 `CAPABILITY_UNAVAILABLE`。需直接打开保存批注的 ATR，可用 `source.source_id` 核对文件。GUI 布局、预设、历史位置和临时标签不导出。v1 只读批注。

### 6.5 `split` — 拆分原始 KTR

```text
split <input.ktr> --out-dir <new-directory> [--tid T] [--max-input-steps U]
split <input.ktr> --out-dir <new-directory> [--tid T] [--start A] [--end B]
```

按 `(tid,invocation_id)` 分组，保留控制记录。指定不存在的线程报 `NOT_FOUND`。两种选取方式如下。

- **按文件顺序拆分**。未传步范围时，先按可选的 `--tid` 筛选，再按物理顺序保留记录，含独立快照。默认读到正文结束。`--max-input-steps` 限制所选输入的非快照记录总数，必须为正。达到上限后，继续保留下一条选中非快照记录之前的跟随快照。
- **按逻辑步截取**。指定 `--start` 或 `--end` 时只选一个线程，与 `--max-input-steps` 互斥。省略 `--tid` 时需要通读 KTR 确认线程唯一，显式指定可提前停止。按该线程重排后的 `[start,end)` 选取，缺省端点为 0 和线程总步数。回执 `scope={tid,start,end}`。倒置或越界报 `OUT_OF_RANGE`。空区间只生成空清单。

逻辑截取按批次内的逻辑顺序写入，将选区首步及切换批次后的首步展开为完整寄存器基线。只带上挂接到所选步骤的快照。若缺少上下文导致子文件无法重新挂接，仍保留快照原始记录，`SNAPSHOT_LINK_UNAVAILABLE` 给出数量和父文件中的首个位置。若同批次时间戳倒退会改变重新索引后的顺序，报 `INVALID_CLOCK`，不提交目录。

- 在目标的同级新临时目录完成写入和校验，最后整体提交为此前不存在的目标目录。写失败时回报已提交状态和残留路径，不覆盖已有目录。子文件用 `tid-<T>-inv-<I>.ktr`，按记录中的批次编号命名。输出文件使用各自的新坐标，不沿用父文件的游标和步号。
- 单值回执 `data={out_dir,manifest_path,file_count,read_records,non_snapshot_records,snapshots,limited,source_integrity,verified,committed}`。目录中的 `manifest.jsonl` 一文件一行，按线程、批次排序。每行 `{schema_version:N,source_id,path,tid,invocation_id:N?,raw_records,non_snapshot_records,snapshots,file_bytes,limited:bool,source_integrity}`。`path` 为相对清单的文件名。清单独立于 stdout，避免为分页重复执行写入。
- `read_records` 统计实际写入并校验的记录，等于 `non_snapshot_records + snapshots`。逻辑截取时 `non_snapshot_records = end - start`。父文件已截取或本次省略了任何输入记录（其他线程、范围外步骤、未挂接快照等）时 `limited=true`。
- 子文件使用 KTR v2，保存子集步数、截取状态、原始完整性及可继承的频率和配置。父日志的丢弃数、失败数、总产出字节等不可分摊的计数保留未知。

<a id="acceptance"></a>

## 7. 实现边界与验收

### 7.1 实现顺序

| 顺序 | 工作 | 交付条件 |
| --- | --- | --- |
| 1 | 统一协议、`schema`、`info`、`decode`、`index` | 无需 GUI 即可枚举线程，核对原文件字节和物理记录，按稳定步号读完整份逻辑索引 |
| 2 | `search`、`memory`、`calls`、`strings`、`check`、`batch` | 通过一次查询得到的位置能在另一命令中直接回查，分页、缺失值、批量和故障恢复可验证 |
| 3 | `stats`、`diff`、`cfg`、`notes`、`split` | 上层分析和归档操作遵守同一个协议，所有列表能读完，现有脚本继续工作 |

三个顺序属于同一版规范。实现时保持 `cortex/cli` 负责命令解析、协议映射和 I/O，`cortex/core` 负责读取、重排、索引、回放和分析。GUI 与 CLI 应共享同一套坐标和统计逻辑。已有归档没有保存的物理关联可在读取 KTR 时按需建立，不能以修改采集协议为前提。

当前容易误用的实现入口如下。后续应在对应层修正能力，避免在 CLI 上套一层不完整的转换。

| 入口 | 实现检查点 |
| --- | --- |
| [现有参数解析](cortex/cli/src/args.rs) 和 [命令分派](cortex/cli/src/main.rs) | 区分旧入口与 v1，保留旧 JSON、文本和文件选项 |
| [物理读取](cortex/core/src/format/reader.rs) 和 [归档](cortex/core/src/engine/archive.rs) | 保留原始字节和未知区段的入口，区分文件身份、原始记录、归档内容 |
| [流式回放](cortex/core/src/engine/session.rs) 和 [索引筛选](cortex/core/src/engine/filter.rs) | 避免在回放前按批次过滤而重新编号，逐页核对过滤前的绝对步号 |
| [步骤展开](cortex/core/src/engine/parsed.rs) 和 [条件查询](cortex/core/src/engine/conditions.rs) | 区分前态、变化量和未知后态，适配区间端点，保留同一步的每次访问 |
| [动态控制流](cortex/core/src/engine/control_flow.rs) 和 [GUI 图分析](cortex/gui/ui/controlFlow/analysis.ts) | 分离观测证据与图推导，保持范围、断点和恢复边一致 |
| [实例](cortex/core/src/engine/profile/instances.rs)、[时间线](cortex/core/src/engine/timeline.rs) 和 [函数差异](cortex/core/src/engine/diff/profile.rs) | 区分内部页长与全局截断。去掉函数差异的 `take(100)` 硬上限，处理独立进程的时钟扫描 |

### 7.2 可复现的全量读取判据

1. **原文件。** 对 `decode --view bytes` 逐页解码，每块起点等于上一块终点。拼接结果的长度和 SHA-256 必须与输入文件相同，包含首字节和最后一字节。KTR 与 ATR 各自验证。
2. **KTR 正文。** 对结构有效的 KTR v1/v2，记录区始于 416。`records_end` 为已验证的尾部起点，无尾部则为文件末尾。物理记录从 0 连号，相邻 `byte_offset+byte_len` 等于下一偏移，最后一条终点为 `records_end`。拼接 `record_base64` 解码结果等于原始正文。空正文允许零条。验证 `raw_records=non_snapshot_records+snapshots` 和 `snapshots=attached_snapshots+unattached_snapshots`，无法判定关联时明确为未知。
3. **线程。** 先取 `info --view threads` 全部页。对每个线程 N 步，按 `decode --tid T` 读到成功终页，步号恰为 `0..N-1`，不漏、不重。`sum(thread.step_count)=counts.indexed_steps`。含控制行的日志另外核对指令行数。不能以 `capture_steps` 作为循环终点。
4. **交叉验证。** 同一份 KTR 建立 ATR 后，比较各线程完整有序的 `(tid,step,pc,insn,invocation_id,call_id,flags)` 序列及分段边界。抽查首尾、跨页和断点处的寄存器、访存、调用关系及 GUI 同步定位。仅原始 KTR 支持的字段不参与 ATR 对等断言。
5. **续读。** 用页长 1、非整页长度、接近预算的页长和跨进程续读重复以上遍历。逐页 JSON、自动 JSONL、批处理三种方式的主键和内容必须一致。以成功终页作为完整读取的判据，保留每页游标直到该页数据已交付。

### 7.3 发布前必须覆盖的场景

| 场景 | 预期行为 |
| --- | --- |
| 同一线程两个批次，第二批次从绝对步 2 开始 | `--inv` 后首步仍为 2。`--start 2 --end 3` 精确取出这一行，`--step 2` 的现场与之相同 |
| 同一批次分布在多段和多个根调用中 | `invocations` 与逐步计数一致，各批次步数和段数之和分别等于线程总步数和总段数 |
| 多线程、重复 PC、连续相同步号多次访存、离散点重读 | 线程互不串号，访问按子序号续读，`--steps 7,2,7` 顺序和重复都保留 |
| 长区间零命中后才出现一条命中 | 首个空页仍有游标，最终取到该行。倒序结果恰为正序的逆序 |
| 超大文本、超小预算、损坏尾部 | 可在原位置改变投影或分片，不能死循环。完整前缀可取，损坏位置明确，字节视图能读到文件末尾 |
| 源文件替换、比较右侧变更、批注编辑、错误游标 | 返回稳定错误，不将新旧页拼在一起。更换页长或可用预算仍可继续 |
| 全零值、未知值、超过 `2^53` 的时间和地址、缺失后态 | JSON 往返不丢精度，零值与未知可区分。断点或末步不能凭空得到确认后态 |
| 孤立快照、部分写入、跨线程重用地址、静态镜像存在 | 快照不消失，未知字节保留空洞，内存结果不跨段或线程拼接 |
| 外部调用可能写入部分字节，随后出现新观测 | `memory` 只标记受影响范围，保留来源，新证据解除对应字节的过期标记。切换编码不改变范围 |
| `calls --limit 1` 与 `--page-size 1` | 分别使用时结果和续读位置一致，同时使用时报错 |
| 有无 `.cidx`、过期文件、损坏位图、跨块倒序检索 | 完整的命中序列、未知步计数与顺扫相同。预算约束逐步检查数，推进量等于检查数与跳过数之和 |
| 递归、根、外部调用、空正文、裁剪区间 | 调用点归父，实例仍可枚举。自身量、包含量、直接子调用数、分位数与定义一致 |
| 时间缺失、逆序、相同 tick、单步零跨度 | 时间轴独立验证，有效时允许空桶，无效时明确报错，仍可按步分桶 |
| CFG 跳过子调用、恢复边、记录断点 | 恢复边单独统计，跨断点无假边。块和循环可回查到观测位置 |
| `cfg --scope self --scan-steps` 限定前缀并翻页 | 子调用正文不占预算，末页保留截取警告，改变上限后旧游标失效 |
| 两次调用前缀相同、单侧结束、模块重定位、无法映射 | 明确返回 `previous/at` 和停止原因。证据不足不报等价，跨源匹配标明依据 |
| 函数差异、实例和诊断问题分别超过 100 条 | 第 101 条以及末条都可达，各类别合计与完整数据一致 |
| 混合有效与无效批请求、取消、中途断流 | 请求 ID 与页一一对应，单项失败可继续，缺尾页不能算成功，写入失败不破坏原文件 |
| 批请求带 BOM、空行、整数与字符串混写、短地址 | 空行无响应，等值参数归一化后可相互续读 |
| 同名 KTR 和空批注 ATR | `info` 与 `notes` 判断一致，KTR 报能力不可用，ATR 成功返回空列表 |
| `split` 过滤线程、从寄存器增量步开始截取、跨批次截取 | 子文件首步寄存器与父文件一致，非快照数和清单合计可核对，空区间不产生子文件 |
| 旧 ATR、缺原始 KTR、目标已存在、限量拆分 | 能力错误与空结果有别。拆分清单可核对，子集状态正确，旧目标未改写 |
| 协议回归 | 所有命令的正常页、空页和错误页均通过对应 Schema。旧四个入口继续按原约定执行 |

**完成标准。** 通过全量读取判据后，AI 才能依据稳定坐标组合分析命令。任何聚合、推断和差异都要保留回查入口，任何无法判定的结果都要说明证据边界。
