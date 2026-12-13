use super::*;

fn sample(cmd: &str) -> (Value, Value, Value) {
	match cmd {
		"info" => (
			json!({"view":"threads","fields":["step_count"]}),
			json!({"unit":"threads"}),
			json!([{"tid":7,"step_count":"1"}]),
		),
		"decode" => (
			json!({"tid":7,"fields":["pc"]}),
			json!({"unit":"step"}),
			json!([{"tid":7,"step":"0","pc":hex(4096)}]),
		),
		"search" => (
			json!({"tid":7,"event":["call"]}),
			json!({"unit":"step","unknown_steps":"0","search_index":"unused","address_index":"unused","cidx":"unused","skipped_steps":"0","checked_steps":"1","scan_start":{"tid":7,"step":"0"},"scan_end":{"tid":7,"step":"0"}}),
			json!([]),
		),
		"memory" => (
			json!({"tid":7,"step":"0","address":hex(32),"length":"1"}),
			json!({"unit":"span","view":"trace","address_space":"va","start":hex(32),"length":"1","segment_id":"0","at":"after","encoding":"base64","address_match":"none","candidate_tags":[]}),
			json!([{"address":hex(32),"byte_len":"1","bytes_base64":null,"known":false,"source":null,
				"access_index":null,"kind":"unknown","confidence":"unknown","reason":"not_recorded",
				"stale":false,"stale_since":null,"stale_call_id":null,"stale_function":null,"observed_address":null}]),
		),
		"calls" => (
			json!({"tid":7,"fields":["self_steps","args"]}),
			json!({"unit":"call"}),
			json!([{"tid":7,"call_id":0,"self_steps":"1","args":([0,1,2,3,4,5,6,7].map(hex))}]),
		),
		"strings" => (
			json!({}),
			json!({"unit":"string","view":"dynamic","encoding":"utf-8","granularity":"history"}),
			json!([]),
		),
		"cfg" => (
			json!({"tid":7,"call":0,"view":"sites","fields":["hits"]}),
			json!({"unit":"sites","scope":"inclusive","tid":7,"call_id":0,
				"scanned_steps":"1","total_steps":"1","truncated":false,
				"site_count":"1","block_count":"1","edge_count":"0","loop_count":"0","excluded_boundaries":"0"}),
			json!([{"site_id":"0","hits":"1"}]),
		),
		"stats" => (
			json!({"group":"thread","fields":["self_steps"]}),
			json!({"unit":"thread","group":"thread","selected_steps":"1","selected_calls":"1","thread_count":"1"}),
			json!([{"key":7,"self_steps":"1"}]),
		),
		"diff" => (
			json!({"mode":"profile","left_tid":7,"right_tid":7}),
			json!({"unit":"function_delta","changed":"0","unchanged":"1","unmatched":"0"}),
			json!([]),
		),
		"check" => (
			json!({}),
			json!({
				"level":"quick","verdict":"pass","capture_integrity":"unknown",
				"coverage":{"file":"complete","records":"not_scanned","steps":"not_scanned","calls":"not_scanned","clock":"not_scanned"},
				"counts":{},"checks":{"header":{"status":"pass","count":"0","first":null,"byte_offset":null}},"first_problem":null
			}),
			json!([]),
		),
		"index" => (
			json!({"out":"run.atr"}),
			json!({
				"path":"run.atr","archive_version":5,"file_bytes":"2048","origin_source_id":"s1","origin_check":"none",
				"rebuilt":false,"thread_count":"1","indexed_steps":"1","call_count":"1","notes_revision":"0","embedded_symbols":"0",
				"attachments":[],"verified":true,"committed":true
			}),
			json!([]),
		),
		"notes" => (json!({}), json!({"unit":"marks","revision":"0"}), json!([])),
		"split" => (
			json!({"out_dir":"pieces"}),
			json!({
				"out_dir":"pieces","manifest_path":"pieces/manifest.jsonl","file_count":"1","read_records":"1",
				"non_snapshot_records":"1","snapshots":"0","limited":false,"source_integrity":"unknown","verified":true,"committed":true
			}),
			json!([]),
		),
		_ => (
			json!({"command":"decode","part":"errors"}),
			json!({"api_version":1,"command":"decode","errors":errors()}),
			json!([]),
		),
	}
}

pub(super) fn examples(cmd: &str) -> Result<Value> {
	let batch = cmd == "batch";
	let name = if batch { "info" } else { cmd };
	let (args, mut data, items) = sample(name);
	let id = if batch { json!("q1") } else { Value::Null };
	let mut scope = Query::new(name, args.clone(), id.clone())?.scope;
	let mut source = json!({
		"kind":"ktr","version":2,"source_id":"s1","trace_id":"t1","identity_basis":"metadata","file_bytes":"1024"
	});
	match name {
		"schema" => source = Value::Null,
		"notes" => {
			source["kind"] = json!("atr");
			source["version"] = json!(5);
		}
		"diff" => {
			data["right_source"] = source.clone();
			scope["left"] = json!({"tid":7,"start":"0","end":"1"});
			scope["right"] = scope["left"].clone();
		}
		_ => {}
	}
	let count = items.as_array().unwrap().len();
	let mut example = json!({
		"input":args,
		"output":{
			"schema_version":1,"command":name,"id":id,"ok":true,"source":source,
			"scope":scope,"data":data,"items":items,"warnings":[],"error":null,
			"page":{"returned":count,"total":count.to_string(),"scanned":null,"complete":true,
				"has_more":false,"next_cursor":null,"stop_reason":"end"}
		}
	});
	if batch {
		example["input"] = json!({});
		example["stdin"] = json!({"id":id,"command":name,"args":args});
		example["stdin"]["args"]["input"] = json!("run.ktr");
	}
	if cmd == "search" {
		example["output"]["page"]["scanned"] = json!("1");
	}
	Ok(json!([example]))
}
