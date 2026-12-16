use super::*;

pub(super) const COMMON: &str =
	"format max_bytes timeout_ms cursor page_size limit fields text_offset text_length other use_other so symbol_source symbol_map metrics progress prefer_atr output";

pub(super) const MAX_RESPONSE_BYTES: u32 = 64 << 20;

pub(super) const COMMANDS: &[(&str, &str, &str)] = &[
	(
		"info",
		"文件、采集和索引目录",
		"overview threads invocations maps symbols sections",
	),
	("decode", "逻辑步骤、物理记录与字节", "steps raw bytes branch"),
	("references", "寄存器定义与使用", "definitions uses"),
	("taint", "正反向污点分析和动态切片导出", "forward backward slice"),
	("search", "检索步骤或访存证据", "steps accesses"),
	("memory", "还原指定时点的字节", "trace static"),
	("calls", "调用实例与层次", "list node ancestors children subtree"),
	("strings", "动态历史、文本汇总与静态字符串", "dynamic static summary"),
	("cfg", "动态控制流图", "blocks sites edges loops dependencies"),
	(
		"stats",
		"工作量、调用关系与时间线",
		"function module thread stack pc mnemonic instances callers callees timeline",
	),
	("diff", "比较执行路径和函数统计", "path profile"),
	("check", "采集和索引诊断", "summary issues"),
	("index", "创建 ATR v5 或配套检索索引", ""),
	("batch", "逐行请求只读会话", ""),
	("session", "查看、预热或关闭当前会话", "status prepare close"),
	("schema", "查询参数和返回类型", ""),
	("notes", "归档书签、批注与别名", "marks aliases bookmark annotate rename"),
	("split", "按线程与批次拆分 KTR", ""),
];

pub(super) fn views(cmd: &str) -> Result<&'static str> {
	COMMANDS
		.iter()
		.find(|(name, _, _)| *name == cmd)
		.map(|(_, _, views)| *views)
		.ok_or_else(|| invalid(format!("Unknown command: {cmd}")))
}

pub(super) fn selector(cmd: &str) -> &'static str {
	match cmd {
		"stats" => "group",
		"diff" => "mode",
		_ => "view",
	}
}

pub(super) fn writable(cmd: &str) -> bool {
	matches!(cmd, "index" | "split")
}

pub(super) fn write_views(cmd: &str) -> &'static str {
	match cmd {
		"notes" => "bookmark annotate rename",
		"taint" => "slice",
		_ => "",
	}
}

pub(super) fn writes(cmd: &str, view: &str) -> bool {
	writable(cmd) || in_set(write_views(cmd), view)
}

pub(super) fn batch_allowed(cmd: &str) -> bool {
	!writable(cmd) && cmd != "batch"
}

pub(super) fn in_set(set: &str, key: &str) -> bool {
	set.split_ascii_whitespace().any(|s| s == key)
}

pub(super) struct Shape {
	pub options: &'static str,
	pub keys: &'static str,
	pub fields: &'static str,
}

impl Shape {
	pub fn list(&self) -> bool {
		!self.keys.is_empty()
	}

	pub fn allows(&self, cmd: &str, view: &str, key: &str) -> bool {
		match key {
			"metrics" | "progress" | "output" => cmd != "schema",
			"numeric_source" => cmd == "search" && view == "steps",
			"prefer_atr" => !matches!(cmd, "schema" | "index" | "check" | "split" | "notes") && !writes(cmd, view)
				&& !matches!((cmd, view), ("decode", "bytes" | "raw") | ("info", "sections" | "maps" | "symbols")),
			"format" | "max_bytes" | "timeout_ms" => cmd != "batch",
			"cursor" | "page_size" | "fields" => self.list(),
			"limit" => cmd == "calls",
			"text_offset" | "text_length" => {
				matches!((cmd, view), ("strings", _) | ("notes", "marks" | "aliases") | ("info", "maps" | "symbols"))
			}
			"so" => {
				!matches!(cmd, "split" | "schema" | "notes" | "check")
					&& !matches!((cmd, view), ("decode", "bytes" | "raw") | ("info", "sections"))
			}
			"other" => matches!(cmd, "diff" | "batch"),
			"symbol_map" => matches!(cmd, "batch" | "calls" | "stats" | "search") || (cmd == "decode" && view == "steps"),
			"symbol_source" => matches!(cmd, "batch" | "diff" | "search")
				|| matches!((cmd, view), ("info", "overview" | "symbols") | ("decode", "steps")),
			"use_other" => cmd == "diff",
			_ => in_set(self.options, key) || (!view.is_empty() && key == selector(cmd)),
		}
	}
}

const CALL_FIELDS: &str = "parent_id invocation_id depth external child_count target_va module target_offset name alias callsite_step body_start body_end return_step self_steps total_steps selected_self_steps selected_total_steps clipped args ret_val return_status body_confidence";
const STEP_FIELDS: &str = "invocation_id segment_id kind pc insn mnemonic operands call_id flags timestamp cpu module module_offset symbol symbol_offset depth events raw_index byte_offset regs_before vectors_before deltas after_status mem call_target svc unavailable";
const SEARCH: &str = "tid start end inv call scope direction scan_steps pc pc_end insn module offset symbol target mnemonic text ignore_case event svc reg equals numeric_source changed changed_to address address_mode length access value byte observed_only";
const METRIC: &str =
	"name module first calls self_steps inclusive_steps min_self median_self p95_self max_self mean_self self_ratio";
const CFG: &str = "tid call scope scan_steps";
pub(super) const BUFFER_FIELDS: &str = "address byte_len bytes_hex bytes_ascii validity_map known stale";
const MEMORY: &str = "byte_len bytes_base64 bytes_hex bytes_ascii known source access_index kind confidence reason stale stale_since stale_call_id stale_function validity_map";
const STRINGS: &str = "tid start end inv call scope address address_mode text exact min_chars";
const CALL_FILTERS: &str = "tid call start end inv target module name external min_depth max_depth direction min_steps min_self_steps sort_by range_mode";

pub(super) fn shape(cmd: &str, view: &str) -> Result<Shape> {
	let (options, keys, fields) = match (cmd, view) {
		("info", "overview") => ("fast", "", ""),
		("info", "threads") => (
			"",
			"tid",
			"step_count call_count external_call_count invocation_count segment_count first_tick last_tick clock_status",
		),
		("info", "invocations") => (
			"tid",
			"tid invocation_id",
			"first_step last_step step_count segment_count root_count",
		),
		("info", "maps") => ("module address address_mode text", "map_id", "start end perms file_offset path"),
		("info", "symbols") => (
			"module address text",
			"symbol_id",
			"module name display_name module_offset va size source",
		),
		("info", "sections") => ("", "section_id", "kind byte_offset byte_len tlv_type status"),
		("decode", "steps") => (
			"tid start end inv call scope step steps before after detail direction",
			"tid step request_index",
			STEP_FIELDS,
		),
		("decode", "branch") => ("tid step", "", ""),
		("references", _) => ("tid step reg at", "tid step", "pc instruction function kind"),
		("taint", "forward" | "backward") => (
			"tid step reg width address length at group_by expand",
			"tid step kind group_step",
			"pc instruction function call_id edges node_count edge_count min_step max_step",
		),
		("taint", "slice") => ("tid step reg width address length at direction out", "", ""),
		("decode", "raw") => (
			"start end direction",
			"raw_index",
			"byte_offset byte_len kind tid cpu timestamp invocation_id raw_flags pc_raw insn_raw reg_mask reg_count words record_base64 link link_status snapshot",
		),
		("decode", "bytes") => (
			"byte_offset byte_length chunk_size",
			"byte_offset",
			"byte_len bytes_base64",
		),
		("search", "steps") => (
			SEARCH,
			"tid step",
			"call_id pc insn matched_fields access_indices confidence external_writes numeric_matches",
		),
		("search", "accesses") => (
			SEARCH,
			"tid step access_index",
			"call_id pc kind address size value byte_offsets confidence external_write",
		),
		("memory", "trace") => (
			"tid step address address_mode length at encoding layout", "address",
			"byte_len bytes_base64 bytes_hex bytes_ascii known source access_index kind confidence reason stale stale_since stale_call_id stale_function observed_address evidence validity validity_map",
		),
		("memory", "static") => ("module offset length encoding layout", "address", MEMORY),
		("calls", "list") => (
			"tid start end inv target module name external min_depth max_depth direction min_steps min_self_steps sort_by range_mode descendant_of",
			"tid call_id",
			CALL_FIELDS,
		),
		("calls", "node" | "ancestors") => ("tid call step", "tid call_id", CALL_FIELDS),
		("calls", "children" | "subtree") => (CALL_FILTERS, "tid call_id", CALL_FIELDS),
		("strings", "dynamic") => (
			"tid start end inv call scope address address_mode text exact min_chars group_by expand",
			"string_id",
			"tid invocation_id address text byte_len first_step last_step occurrences until confidence group_id versions group_start group_end",
		),
		("strings", "summary") => (
			STRINGS, "string_id",
			"text byte_len occurrences histories thread_count first_seen last_seen",
		),
		("strings", "static") => (
			"module text min_chars fallback",
			"string_id",
			"module module_offset text byte_len tid address first_step last_step confidence",
		),
		("cfg", "sites") => (
			"tid call scope block scan_steps",
			"site_id",
			"block_id pc insn mnemonic operands first_step last_step hits",
		),
		("cfg", "blocks") => (
			"tid call scope loop scan_steps",
			"block_id",
			"entry_site exit_site site_count entry_hits first_step last_step in_degree out_degree",
		),
		("cfg", "edges") => (
			CFG,
			"edge_id",
			"from_site to_site from_block to_block kind resumed hits first_from_step first_to_step timed_hits ticks",
		),
		("cfg", "dependencies") => (
			"tid call scope scan_steps edge",
			"edge_id block_id",
			"from_block to_block kind hits join_block dependent_count first_step block_step",
		),
		("cfg", "loops") => (
			CFG,
			"loop_id",
			"header_block latch_block block_count back_edge_hits first_step last_step confidence",
		),
		("stats", "function" | "module" | "thread") => ("tid start end min_steps min_self_steps sort_by direction", "key", METRIC),
		("stats", "stack") => (
			"tid start end",
			"frame_id",
			"parent_frame_id tid target_va name depth calls self_steps inclusive_steps first",
		),
		("stats", "pc" | "mnemonic") => ("tid start end", "key", "hits first last ratio"),
		("stats", "instances") => (
			"tid start end target min_steps min_self_steps sort_by direction",
			"tid call_id",
			"callsite_step body_start self_steps inclusive_steps child_calls clipped high",
		),
		("stats", "callers" | "callees") => ("tid start end target", "target_va", "module name first calls steps"),
		("stats", "timeline") => (
			"tid start end axis bins",
			"bin_index",
			"start end steps first_tick last_tick calls memory_steps max_depth boundaries gap",
		),
		("diff", "path") => (
			"left_tid right_tid left_call right_call left_start left_end right_start right_end scope include_code",
			"",
			"",
		),
		("diff", "profile") => (
			"left_tid right_tid include_unchanged",
			"key",
			"match_basis confidence status left right delta",
		),
		("check", "summary") => ("level tid", "", ""),
		("check", "issues") => (
			"level tid kind",
			"issue_id",
			"kind severity tid step call_id raw_index byte_offset expected actual confidence message",
		),
		("index", "") => ("out accelerate", "", ""),
		("batch", "") => ("stdin result_file", "", ""),
		("session", _) => ("", "", ""),
		("schema", "") => ("command part", "", ""),
		("notes", "bookmark") => ("tid step clear revision", "", ""),
		("notes", "annotate") => ("tid step text clear revision", "", ""),
		("notes", "rename") => ("tid call name clear revision", "", ""),
		("notes", "marks") => ("tid start end bookmarked text", "tid step", "call_id bookmark note"),
		("notes", "aliases") => ("module text", "module relative address", "name original_name"),
		("split", "") => ("out_dir max_input_steps tid start end", "", ""),
		_ => return Err(error::choice(selector(cmd), view, views(cmd)?)),
	};
	Ok(Shape { options, keys, fields })
}

pub(super) const EVENTS: &str = "call return branch svc memory snapshot gap atomic_skip loop_break external_return control full_regs call_return function_return";
pub(super) const ISSUES: &str = "header record_layout trailer archive_page symbol_parse accounting subset segment_boundary discontinuity unfinished_call missing_tick reversed_tick unattached_snapshot step_count_mismatch";

#[derive(Clone, Copy)]
pub(super) enum Kind {
	Flag,
	Number(u32, u32),
	Decimal(bool),
	Hex(usize),
	Enum(&'static str),
	Array,
	Text,
}

pub(super) fn kind(cmd: &str, key: &str) -> Kind {
	use Kind::*;
	match key {
		"fast" | "ignore_case" | "changed" | "include_code" | "include_unchanged" | "bookmarked" | "use_other"
		| "clear" | "accelerate" | "stdin" | "observed_only" | "metrics" | "progress" | "prefer_atr" | "exact" => Flag,
		"tid" | "inv" | "call" | "svc" | "min_depth" | "max_depth" | "descendant_of" | "left_tid" | "right_tid" | "left_call" | "right_call" => {
			Number(0, u32::MAX)
		}
		"width" => Number(4, 8),
		"before" | "after" => Number(0, u32::MAX),
		"min_chars" => Number(4, u32::MAX),
		"timeout_ms" => Number(1, u32::MAX),
		"chunk_size" | "text_length" => Number(1, 65536),
		"page_size" | "limit" => Number(1, 4096),
		"bins" => Number(1, 1024),
		"max_bytes" => Number(1024, MAX_RESPONSE_BYTES),
		"step" | "start" | "end" | "left_start" | "left_end" | "right_start" | "right_end" | "block" | "loop"
		| "byte_offset" | "byte_length" | "edge" | "revision" | "text_offset" | "min_steps" | "min_self_steps" => Decimal(false),
		"expand" => Decimal(false),
		"group_by" if cmd == "strings" => Enum("history"),
		"group_by" => Enum("call"),
		"range_mode" => Enum("overlap start contained"),
		"output" => Enum("full compact summary"),
		"layout" => Enum("spans contiguous"),
		"numeric_source" => Enum("any register change memory immediate"),
		"length" | "scan_steps" | "max_input_steps" => Decimal(true),
		"insn" => Hex(8),
		"byte" => Hex(2),
		"address" | "offset" | "pc" | "pc_end" | "target" | "equals" | "changed_to" | "value" => Hex(16),
		"view" | "group" | "mode" => Enum(views(cmd).unwrap_or("")),
		"format" if cmd == "memory" => Enum("json jsonl base64 hex ascii coverage"),
		"format" => Enum(if writable(cmd) { "json" } else { "json jsonl" }),
		"sort_by" if cmd == "calls" => Enum("start total_steps self_steps"),
		"sort_by" => Enum("total_steps self_steps"),
		"scope" if cmd == "strings" => Enum("subtree self inclusive"),
		"scope" => Enum("inclusive self"),
		"part" => Enum("args result errors examples"),
		"direction" if cmd == "taint" => Enum("forward backward"),
		"direction" => Enum("asc desc"),
		"level" => Enum("quick full"),
		"kind" => Enum(ISSUES),
		"at" => Enum("after before"),
		"encoding" => Enum("base64 hex ascii coverage"),
		"fallback" => Enum("observed"),
		"address_mode" => Enum("auto exact"),
		"detail" => Enum("compact full"),
		"axis" => Enum("step time"),
		"external" => Enum("yes no"),
		"access" => Enum("any read write snapshot"),
		"so" | "steps" | "fields" | "event" => Array,
		_ => Text,
	}
}

pub(super) fn required(cmd: &str, view: &str) -> &'static str {
	match (cmd, view) {
		("references", _) => "step reg",
		("taint", "slice") => "step direction out",
		("taint", _) | ("decode", "branch") | ("notes", "bookmark" | "annotate") => "step",
		("notes", "rename") => "call",
		("memory", "trace") => "step address length",
		("memory", "static") => "module offset length",
		("calls", "children" | "subtree") | ("cfg", _) => "call",
		("stats", "instances" | "callers" | "callees") => "target",
		("split", _) => "out_dir",
		_ => "",
	}
}

pub(super) fn selection(cmd: &str, view: &str) -> &'static str {
	match (cmd, view) {
		("diff", _) => "left_tid right_tid",
		("taint" | "references", _) | ("decode", "branch") | ("notes", "bookmark" | "rename" | "annotate") => "tid",
		("memory", "trace") | ("cfg", _) | ("stats", "timeline") => "tid",
		("calls", v) if v != "list" => "tid",
		_ => "",
	}
}
