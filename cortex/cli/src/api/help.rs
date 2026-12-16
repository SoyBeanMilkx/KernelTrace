use super::*;
use spec::{COMMANDS, Kind, in_set, selector};

const OTHER: &str = "diff 默认在主输入内比较。单次用 --other PATH 选择右侧。batch 可在启动时绑定 --other，再按请求用 args.use_other=true 选用。也可直接传 args.other 路径，已有绑定时须指向同一文件。";
const THREAD: &str = "逻辑步从 0 开始，区间左闭右开。单线程可省略线程号，显式指定优先。多线程按步、批次或调用定位时用 --tid，diff 用 --left-tid 和 --right-tid。";
const BATCH: &str =
	"batch 从 stdin 逐行读取 UTF-8 JSONL，--stdin 可省略。每行一个只读请求 {id,command,args}，立即返回一页。首次成功的非 schema 请求可用 args.input 绑定文件，后续请求共享索引。session 的 close 释放文件，下一条请求可重新绑定。EOF 结束进程。";
const SO: &str = "--so PATH 可重复，附加本地 ELF，支持 .gnu_debugdata。索引保存主模块镜像及匹配外部库的函数符号。";
const SYMBOLS: &str =
	"--symbol-source original.ktr 为 ATR v5 补充原 KTR 的符号表。未采集的模块符号和静态镜像仍需 --so。";
const SYMBOL_MAP: &str = "--symbol-map PATH 为本次会话载入符号别名，不改写日志。batch 仅在启动时接受该参数。";

fn directory() -> Value {
	let commands: Vec<_> = COMMANDS
		.iter()
		.map(|(name, summary, _)| json!({"name":name,"summary":summary}))
		.collect();
	json!({
		"api_version":1, "command":null, "commands":commands,
		"usage":"cortex --api 1 <command> [input] [options]",
		"help":"cortex --api 1 <command> --help",
		"schema":"cortex --api 1 schema --command <command>",
		"examples":["cortex --api 1 info run.ktr --fast","cortex --api 1 info run.atr --view threads","cortex --api 1 batch run.atr"],
		"notes":["schema 和帮助无需输入文件。其余命令读取本地 KTR 或 ATR。",THREAD,BATCH,OTHER,SO,SYMBOLS,SYMBOL_MAP]
	})
}

fn example(cmd: &str) -> (&'static str, &'static str) {
	match cmd {
		"info" => (
			"run.ktr --view symbols",
			"先用 --fast 查看能力，用 --view threads 获取线程号。symbols 按 --module 查询时，data.module_status 区分未映射与未记录符号。",
		),
		"decode" => (
			"run.atr --tid 7 --step 12 --before 2 --after 2",
			"单步窗口用 --step，离散位置用 --steps 7,2,7。raw 仅限 KTR，bytes 读取文件本身。",
		),
		"references" => (
			"run.atr --tid 7 --step 12 --reg X0 --view definitions",
			"definitions 默认查指令执行前的值来自哪一步，uses 默认查执行后的值在被覆盖前由哪些指令读取。--at before|after 可切换。内存引用用 search --view accesses --address 与 --length。",
		),
		"taint" => (
			"run.atr --tid 7 --step 12 --view backward --reg X0 --at after",
			"forward 和 backward 从指定步骤的寄存器或内存追踪数据依赖。使用 --reg X0 [--width 4|8] 或 --address 0x1000 --length 8（最多 65536 字节）。默认取执行后的值。最后一页的 data.stop 给出停止原因。--view slice --direction forward|backward --out slice.json 导出完整切片，目标文件须不存在。",
		),
		"search" => (
			"run.atr --tid 7 --event call --page-size 20",
			"steps 至少需要一个条件。--event 可重复。--scan-steps 限制每页扫描量，空页也可能有游标。--address 配合 --access write 会包含推断的外部写入，--observed-only 可排除它们。",
		),
		"memory" => (
			"run.atr --tid 7 --step 12 --address 0x1000 --length 32 --encoding hex",
			"trace 查询时点证据，检查 known 和 stale。static 用 --module、--offset 和 --length 读静态镜像。--encoding 选择字节编码，兼容 --format hex|ascii|base64|coverage。coverage 仅输出区间与证据状态，不返回字节。如同时传入两种写法，编码必须一致。",
		),
		"calls" => (
			"run.atr --view list --min-steps 100 --sort-by total_steps",
			"node 和 ancestors 使用 --call 或 --step 定位，两者互斥。指定任一参数默认查看 node。--limit 是 --page-size 的别名。",
		),
		"strings" => (
			"run.atr --view summary --tid 7 --call 0 --scope self --min-chars 6",
			"dynamic 默认全局查询。--call 使用 calls 返回的 call_id，默认包含子调用（subtree 或 inclusive），--scope self 仅看自身。未记录函数体时只看调用点。按 first_step 筛选，occurrences 仍按 invocation 统计。可叠加 --inv 和 --text。static 需要归档内镜像或附加 SO。可用 --fallback observed 查看只读文件映射内的已观测字符串。",
		),
		"cfg" => (
			"run.atr --tid 7 --call 0 --scope self --scan-steps 10000",
			"--view dependencies 列出有控制依赖的已观测分支边。追加 --edge 编号列出受控块，编号与相同范围内的 edges 一致。--scan-steps 限制建图步数，默认扫描全部正文。即使已读完分页，也要检查 data.truncated。",
		),
		"stats" => (
			"run.atr --group function --min-self-steps 100 --sort-by self_steps",
			"按 --group 聚合。instances、callers 和 callees 用 --target 指定目标虚拟地址。",
		),
		"diff" => (
			"run.atr --mode profile --other next.atr --left-tid 7 --right-tid 8",
			"path 比较顺序，每侧可选调用或步范围。profile 比较函数统计。",
		),
		"check" => (
			"run.atr --level full --view issues",
			"默认快速检查，--level full 扫描全量证据。",
		),
		"index" => (
			"run.ktr --out run.atr",
			"用 --out 写入新归档，或对 ATR 使用 --accelerate 创建检索索引。",
		),
		"session" => (
			"run.ktr --view prepare --prefer-atr --metrics",
			"status 查看绑定和缓存状态，prepare 加载索引，close 仅限 batch。需要连续查询时保持同一个 batch 进程运行。",
		),
		"batch" => ("run.atr --stdin", BATCH),
		"schema" => (
			"--command decode --part args",
			"省略 --command 列出命令目录。指定命令后可用 --part 选择参数、结果、错误定义或示例。",
		),
		"notes" => (
			"run.atr --view marks --bookmarked",
			"marks 和 aliases 读取 ATR。bookmark --step 添加书签，annotate --step 配合 --text 写批注，rename --call 配合 --name 重命名函数。写入视图用 --clear 清除对应项。可传 --revision 防止覆盖新版本。",
		),
		"split" => (
			"run.ktr --tid 7 --start 12 --end 24 --out-dir pieces",
			"指定步范围按逻辑顺序截取，否则按文件顺序拆分。--max-input-steps 与步范围互斥。",
		),
		_ => ("run.atr", "详细参数见 schema。"),
	}
}

fn argument(cmd: &str, key: &str) -> Value {
	match spec::kind(cmd, key) {
		Kind::Flag => json!("flag"),
		Kind::Number(_, _) if key == "width" => json!([4,8]),
		Kind::Number(lo, hi) => json!(format!("{lo}..{hi}")),
		Kind::Decimal(positive) => json!(if positive { "positive u64" } else { "u64" }),
		Kind::Hex(_) if matches!(key, "offset" | "equals") => json!("u64 or 0xHEX"),
		Kind::Hex(n) => json!(format!("0xHEX (1..{n})")),
		Kind::Enum(values) => json!(values.split_ascii_whitespace().collect::<Vec<_>>()),
		Kind::Array if key == "event" => json!(spec::EVENTS.split_ascii_whitespace().collect::<Vec<_>>()),
		Kind::Array if key == "so" => json!("path"),
		Kind::Array if key == "steps" => json!("u64,..."),
		Kind::Array => json!("field,..."),
		Kind::Text if in_set("out out_dir other result_file symbol_source symbol_map", key) => json!("path"),
		Kind::Text => json!("string"),
	}
}

fn options(cmd: &str, views: &str, q: &Query) -> Result<Value> {
	let schema = schema::run(q)?.data;
	let variants: Vec<_> = if views.is_empty() {
		vec![cmd]
	} else {
		views.split_ascii_whitespace().collect()
	};
	let cli = &schema["args"]["x-cli"]["views"];
	let mut options = json!({});
	for &name in &variants {
		let params = cli[name]["options"]
			.as_object()
			.ok_or_else(|| error("INTERNAL_ERROR", "Missing command options"))?;
		for (key, param) in params {
			let Some(flag) = param["flag"].as_str() else { continue };
			if options.get(flag).is_some() {
				continue;
			}
			let mut opt = json!({"value":argument(cmd, key)});
			if cmd == "references" && key == "at" {
				opt["defaults"] = json!({"definitions":"before","uses":"after"});
			} else if cmd == "stats" && key == "sort_by" {
				opt["defaults"] = json!({"function":"self_steps","module":"self_steps","thread":"self_steps","instances":"total_steps"});
			} else if cmd == "calls" && key == "direction" {
				opt["defaults"] = json!({"start":"asc","self_steps":"desc","total_steps":"desc"});
			} else if let Some(default) = param.get("default") {
				opt["default"] = default.clone();
			}
			if param["syntax"] == "repeat" {
				opt["repeat"] = json!(true);
			}
			let matching = |predicate: &dyn Fn(&str) -> bool| {
				variants
					.iter()
					.copied()
					.filter(|view| predicate(view))
					.collect::<Vec<_>>()
			};
			let allowed = matching(&|v| cli[v]["options"].get(key).is_some());
			if allowed.len() != variants.len() {
				opt["views"] = json!(allowed);
			}
			for (label, applies) in [
				(
					"required",
					matching(&|v| key == "mode" || in_set(spec::required(cmd, v), key)),
				),
				("multi_thread", matching(&|v| in_set(spec::selection(cmd, v), key))),
			] {
				if applies.len() == variants.len() {
					opt[label] = json!(true);
				} else if !applies.is_empty() {
					opt[label] = json!(applies);
				}
			}
			options[flag] = opt;
		}
	}
	Ok(options)
}

fn command(cmd: &str, q: &Query) -> Result<Value> {
	let &(_, summary, views) = COMMANDS
		.iter()
		.find(|(name, _, _)| *name == cmd)
		.ok_or_else(|| invalid(format!("Unknown command: {cmd}")))?;
	let input = match cmd {
		"schema" => "",
		"batch" => " [input]",
		"notes" => " <input.atr>",
		"split" => " <input.ktr>",
		_ => " <input>",
	};
	let (args, hint) = example(cmd);
	let options = options(cmd, views, q)?;
	let mut notes = vec![hint];
	if cmd != "schema" {
		notes.push("--output full 默认保留完整响应。compact 省略重复的来源和查询范围。summary 只返回本页计数、首尾键和元数据，items 为空。检查 page.has_more 和 warnings。");
	}
	match cmd {
		"batch" => notes.push("--result-file PATH 新建 JSONL 文件，逐条写入响应并刷新。终端回执的 offset 和 bytes 是文件内字节位置和含换行的长度。请求可单独覆盖 --output。"),
		"memory" => notes.push("--layout contiguous 连续显示 hex 或 ascii。compact 默认合并，指定来源字段或 Base64 时按 spans 返回。validity_map 每字节一位，K 已知，S 可能过期，? 未知，C 冲突，B 生命周期边界。"),
		"calls" => notes.push("list 用 --descendant-of ID 排除根节点和祖先。children 仅看直接子调用，subtree 包含根节点。三者支持 --min-depth、--max-depth 和 --range-mode overlap|start|contained，依次按相交、调用点落入、完整落入 [start,end) 筛选。"),
		"strings" => notes.push("dynamic 和 summary 可按 first_step 使用 --start 和 --end，右边界不含。dynamic 用 --group-by history 折叠同线程、调用和地址的连续增长版本，--expand GROUP_ID 展开对应组。"),
		"search" => notes.push("steps 的 --equals 支持十进制或 0x 十六进制。省略 --reg 时搜索步前通用寄存器、确认的寄存器变化值、标量访存值和整数立即数。--numeric-source 可限定来源，numeric_matches 返回每个命中位置。"),
		_ => {}
	}
	let write_views: Vec<_> = spec::write_views(cmd).split_ascii_whitespace().collect();
	if !write_views.is_empty() {
		notes.push("write_views 列出的写入操作仅支持单次 JSON 命令，batch 只接受读取请求。");
	}
	if matches!(cmd, "info" | "check") {
		notes.push("日志明确标记最终状态缺失时，采集计数为 null，capture.observed_drops 是已观测到的丢弃数下界。旧版 META 保留原计数。");
		notes.push("capture.vector_coverage 描述 Q/V 记录状态。vec_missing 为未取得向量值的次数，null 表示未报告。vector_records 是附加记录数，不占用步号。");
		notes.push("capture.snapshot_coverage 在明确发生快照读取不完整或丢弃时为 partial。snap_read_errors 统计读取不完整次数，null 表示未报告。dropped_snap 统计写入丢弃的快照记录。两项均为 0 仍不能确认快照覆盖完整。");
	}
	if cmd == "strings" {
		notes.push("summary 按完整文本合并动态历史。跨线程不比较步号，first_seen、last_seen 为 null。用 dynamic 配合 --text 和 --exact 查看原始历史。");
	}
	if matches!(cmd, "calls" | "stats") {
		notes.push("--min-steps 含子调用，--min-self-steps 只计自身。步数默认降序，可用 --direction asc。calls 按单次调用筛选，stats 按选区内的分组结果筛选，total_steps 对应 inclusive_steps。");
	}
	if cmd == "taint" {
		notes.push("data.summary 累计到当前页，status 为 partial、complete 或 interrupted。中断时查看 data.stop.step、reason 和 missing_evidence。");
		notes.push("forward、backward 用 --group-by call 折叠同一调用内连续的依赖节点。追加 --expand STEP 展开对应 group_step，保留其余分组。");
	}
	if matches!(cmd, "taint" | "references" | "decode") {
		notes.push("page.has_more 只表示是否还有分页。用 data.stop 的 code、reason 和 complete 判断分析为何结束及结论是否完整。分支定义使用 data.definition.stop。");
	}
	if cmd == "memory" {
		notes.push("trace 的 source 是最近观测位置，可能是读取或快照。evidence 表示证据来源，validity 区分 known、stale、boundary、unknown。写入历史用 search --view accesses --access write。");
		notes.push("外部调用推断出的字节以返回步为 source，access_index 为 null。stale 表示值可能已被覆盖。--at before 包含已返回调用的影响，排除该步指令自身的访存。");
	}
	if cmd == "decode" {
		notes.push("vectors_before 返回步前 V0–V31，每项为 128 位十六进制字符串，高位在前。未知值为 null。raw 视图中的 vector 记录关联到所属步。");
		notes.push("--view branch --step 解读条件分支、判定值来源与实际后继。后继缺失或跨记录边界时 observed 和 matches 为 null。");
		notes.push("steps 默认每页 1 MiB。--detail full 或 --fields mem 的单步数据超出预算时可独占一页，最多 64 MiB。显式 --max-bytes 始终为硬上限。");
	}
	for (flag, text) in [
		("--metrics", "每个成功响应的耗时、索引复用状态和进程峰值内存以 JSONL 输出到 stderr。ktr_build 的读、解析、排队阶段与写索引并行。"),
		("--progress", "索引构建或恢复的进度以 JSONL 输出到 stderr。"),
		("--prefer-atr", "优先复用来源匹配的同名 ATR。缺失或无法验证时读取原始 KTR，不自动写入文件。"),
		("--tid", THREAD),
		("--left-tid", THREAD),
		("--other", OTHER),
		("--so", SO),
		("--symbol-source", SYMBOLS),
		("--symbol-map", SYMBOL_MAP),
		(
			"--address-mode",
			"动态地址默认 auto，无标签查询可匹配带顶字节标签的地址。exact 比较完整地址。",
		),
		(
			"--cursor",
			"默认每页 100 行。按 page.next_cursor 传 --cursor 续读，或使用 --format jsonl 自动读完。",
		),
	] {
		if options.get(flag).is_some() {
			notes.push(text);
		}
	}
	let mut data = json!({
		"api_version":1, "command":cmd, "summary":summary, "batch":spec::batch_allowed(cmd), "writes":spec::writable(cmd) || !write_views.is_empty(), "write_views":write_views,
		"usage":format!("cortex --api 1 {cmd}{input} [options]"),
		"selector":(!views.is_empty()).then(|| format!("--{}", selector(cmd))),
		"options":options, "notes":notes, "examples":[format!("cortex --api 1 {cmd} {args}")],
		"schema":format!("cortex --api 1 schema --command {cmd}")
	});
	if cmd == "batch" {
		data["stdin"] = json!({
			"format":"jsonl", "commands":COMMANDS.iter().filter_map(|&(cmd, _, _)| spec::batch_allowed(cmd).then_some(cmd)).collect::<Vec<_>>(),
			"mapping":"去掉 --，连字符改为下划线。列表用数组，续读时重传参数并添加 args.cursor。可省略 format 或设为 json，memory 兼容 hex、ascii、base64 和 coverage。--prefer-atr、--so、--symbol-source 和 --symbol-map 仅在启动时指定。",
			"example":{"id":"q1","command":"info","args":{"input":"run.atr","view":"threads"}}
		});
	}
	Ok(data)
}

pub(super) fn run(cmd: Option<&str>, out: &mut dyn Write) -> Result<i32> {
	let args = cmd.map_or_else(|| json!({}), |name| json!({"command":name,"part":"args"}));
	let mut q = Query::new("schema", args, Value::Null)?;
	let data = match cmd {
		Some(name) => command(name, &q)?,
		None => directory(),
	};
	q.cmd = "help".into();
	q.scope = json!({"command":cmd});
	let (buf, _) = Page::new(data).finish(&q, None)?;
	out.write_all(&buf)?;
	out.flush()?;
	Ok(0)
}
