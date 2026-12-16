use super::*;

fn named(keys: &str, schema: Value) -> Value {
	let mut props = json!({});
	for name in words(keys) {
		props[name] = schema.clone();
	}
	object(props)
}

fn counts() -> Value {
	named(
		"capture_steps raw_records non_snapshot_records vector_records snapshots attached_snapshots unattached_snapshots indexed_steps instruction_steps threads maps symbols",
		nullable(ty("U")),
	)
}

fn capture() -> Value {
	let mut observed = nullable(ty("U"));
	observed["description"] = json!("Lower bound on dropped records when result_flags indicates missing final status.");
	object(json!({
		"integrity":ty("Integrity"),"result_flags":nullable(ty("N")),
		"lossless":choice("disabled unknown"),"snapshot_coverage":choice("disabled partial unknown"),
		"observed_drops":observed,
		"written_bytes":nullable(ty("U")),"dropped_snap":nullable(ty("U")),"snap_read_errors":nullable(ty("U")),
		"vec_missing":nullable(ty("U")),"vector_coverage":choice("disabled partial unknown no_reported_gaps"),
		"meta":nullable(object(json!({
			"cntfrq":ty("U"),"total_steps":nullable(ty("U")),"dropped_records":nullable(ty("U")),
			"atomic_skips":nullable(ty("U")),"ext_skips":nullable(ty("U")),"cfg_flags":ty("N")
		}))),
		"accounting":nullable(object(json!({
			"produced_bytes":ty("U"),"slot_failures":ty("U"),"record_errors":ty("U"),
			"loop_breaks":ty("U"),"stop_reason":ty("N")
		}))),
		"subset":nullable(object(json!({
			"steps":ty("U"),"limited":ty("boolean"),"cntfrq":nullable(ty("U")),
			"cfg_flags":nullable(ty("N")),"source_integrity":ty("Integrity")
		})))
	}))
}

fn overview() -> Value {
	let cap = object(json!({"status":choice("available unavailable unchecked"),"reason":nullable(ty("string"))}));
	object(json!({
		"arch":ty("string"),"target_pid":{"type":"integer","minimum":i32::MIN,"maximum":i32::MAX},
		"module_name":ty("string"),"module_base":ty("A"),"entry_pc":ty("A"),
		"ranges":list(object(json!({"start":ty("A"),"end":ty("A")}))),
		"origin":object(json!({
			"ktr_version":nullable(ty("N")),"ktr_bytes":nullable(ty("U")),"origin_check":choice("none metadata sha256")
		})),
		"index":object(json!({
			"state":choice("unloaded ready rebuilt"),"revision":nullable(ty("string")),"rules_version":ty("string")
		})),
		"counts":counts(),"capture":capture(),
		"capabilities":named("bytes ktr_raw sections steps invocations maps symbols registers memory calls dynamic_strings static_strings cfg taint references stats diff clock notes split",cap)
	}))
}

fn check() -> Result<Value> {
	let issue = items::row("check", "issues", &shape("check", "issues")?);
	let status = object(json!({
		"status":choice("pass warning fail not_scanned unavailable"),
		"count":nullable(ty("U")),"first":nullable(ty("Loc")),"byte_offset":nullable(ty("U"))
	}));
	let mut data = object(json!({
		"level":choice("quick full"),"verdict":choice("pass warning fail unknown"),
		"coverage":named("file records steps calls clock",choice("complete partial not_scanned unavailable")),
		"capture_integrity":ty("Integrity"), "counts":{"anyOf":[counts(),{"type":"object","maxProperties":0}]},
		"checks":dictionary(status),"first_problem":nullable(issue)
	}));
	data["properties"]["capture"] = capture();
	Ok(data)
}

fn stats(view: &str) -> Value {
	let mut props = json!({
		"unit":{"const":view},"group":{"const":view},"selected_steps":ty("U"),"selected_calls":ty("U"),"thread_count":ty("U")
	});
	if view == "instances" {
		props["histogram"] = list(object(
			json!({"lower":ty("U"),"upper":nullable(ty("U")),"count":ty("U")}),
		));
		props["eligible_count"] = ty("U");
		props["outlier_above"] = nullable(ty("U"));
	} else if view == "timeline" {
		props["axis"] = choice("step time");
		props["bins"] = bounds(1, 1024);
		props["ticks"] = nullable(ty("U"));
		props["cntfrq"] = nullable(ty("U"));
		props["clock_status"] = ty("Clock");
	}
	object(props)
}

fn path() -> Value {
	let pair = object(json!({"left":nullable(ty("Site")),"right":nullable(ty("Site"))}));
	object(json!({
		"right_source":ty("Source"),"result":choice("equal different unknown"),"confidence":ty("Confidence"),
		"reason":choice("boundary unmapped path context instruction call_target left_end right_end equal"),
		"match_basis":choice("va image_offset mixed unknown"),"include_code":ty("boolean"),
		"matched":ty("U"),"previous":nullable(pair.clone()),"at":pair
	}))
}

fn schema() -> Value {
	let command = object(json!({
		"name":ty("string"),"summary":ty("string"),"input_kinds":list(ty("string")),
		"views":list(ty("string")),"write_views":list(ty("string")),"batch":ty("boolean"),"writes":ty("boolean"),"paged":ty("boolean")
	}));
	let overview = object(json!({
		"api_version":{"const":1},"program_version":ty("string"),"default_format":{"const":"json"},
		"commands":list(command),"types":ty("object"),"limits":ty("object"),"exit_codes":ty("object")
	}));
	let errors = list(object(json!({
		"code":ty("string"),"exit_code":ty("N"),"condition":ty("string"),"retryable":ty("boolean")
	})));
	let mut details = object(json!({"command":ty("string"),"api_version":{"const":1}}));
	details["properties"]["args"] = ty("object");
	details["properties"]["result"] = ty("object");
	details["properties"]["errors"] = errors;
	details["properties"]["examples"] = list(ty("object"));
	details["anyOf"] = json!([{"required":["args"]},{"required":["result"]},{"required":["errors"]},{"required":["examples"]}]);
	json!({"oneOf":[overview,details]})
}

fn taint_summary() -> Value {
	object(json!({
		"nodes":ty("U"), "edges":ty("U"), "groups":ty("U"),
		"min_step":nullable(ty("U")), "max_step":nullable(ty("U")),
		"status":choice("partial complete interrupted")
	}))
}

fn stop() -> Value {
	object(json!({
		"step":nullable(ty("U")), "reason":ty("string"),"code":choice(analysis::STOP_CODES),"complete":ty("boolean"),
		"missing_evidence":nullable(ty("string"))
	}))
}

pub(super) fn data(cmd: &str, view: &str) -> Result<Value> {
	Ok(match (cmd, view) {
		("session", _) => object(json!({
			"pid":ty("N"),"state":choice("open ready closed"),"backend":choice("unloaded atr ktr"),
			"peak_rss_bytes":nullable(ty("U")),"archive_cache":choice("off pending hit missing unverified invalid attachments")
		})),
		("info", "overview") => overview(),
		("info", "symbols") => object(json!({
			"unit":{"const":"symbols"},"symbol_count":ty("U"),"module_count":ty("U"),
			"module_status":nullable(choice("available not_recorded not_mapped"))
		})),
		("info", "sections") => object(json!({"unit":{"const":"section"}})),
		("decode", "branch") => object(json!({
			"tid":ty("N"),"step":ty("U"),"pc":ty("A"),"insn":ty("W"),"instruction":ty("string"),
			"test":ty("string"),"taken":ty("boolean"),"target":ty("A"),"fallthrough":ty("A"),
			"expected":ty("A"),"observed":nullable(ty("A")),"matches":nullable(ty("boolean")),
			"source":nullable(ty("string")),
			"definition":nullable(object(json!({"stop":stop(),"hit":nullable(object(json!({
				"tid":ty("N"),"step":ty("U"),"pc":ty("A"),"kind":{"const":"Definition"},
				"instruction":ty("string"),"function":ty("string")
			})))})))
		})),
		("taint", "slice") => object(json!({
			"out":ty("string"), "format":{"const":"cortex.dynamic-data-slice"}, "version":{"const":1},
			"nodes":ty("U"),"scanned":ty("U"),"stop":stop(),"summary":taint_summary()
		})),
		("taint", _) => object(json!({
			"unit":choice("nodes groups"), "stop":nullable(stop()), "summary":taint_summary()
		})),
		("references", _) => object(json!({
			"unit":{"const":"references"}, "stop":nullable(stop())
		})),
		("decode", "steps") => {
			let mut schema = object(json!({"unit":{"const":"step"}}));
			schema["properties"]["window"] = object(json!({
				"start":ty("U"),"end":ty("U"),"clipped_before":ty("boolean"),"clipped_after":ty("boolean")
			}));
			schema
		}
		("decode", "raw") => object(json!({"unit":{"const":"record"},"records_start":ty("U"),"records_end":ty("U")})),
		("decode", "bytes") => object(json!({
			"unit":{"const":"byte_chunk"},"byte_offset":ty("U"),"byte_length":ty("U"),"file_bytes":ty("U")
		})),
		("search", _) => object(json!({
			"unit":{"const":if view=="steps" {"step"} else {"access"}},"unknown_steps":ty("U"),
			"search_index":choice("unused missing invalid used"),"cidx":choice("unused missing invalid used"),
			"address_index":choice("unused used"),"skipped_steps":ty("U"),"checked_steps":ty("U"),
			"scan_start":nullable(ty("Loc")),"scan_end":nullable(ty("Loc"))
		})),
		("memory", _) => {
			let mut fields = json!({
				"encoding":choice("base64 hex ascii coverage"),
				"unit":choice("span buffer"),"view":{"const":view},"address_space":choice("va module_offset"),
				"start":ty("A"),"length":ty("U"),"segment_id":nullable(ty("U")),"at":nullable(choice("before after"))
			});
			if view == "trace" {
				fields["address_match"] = choice("exact none tbi ambiguous");
				fields["candidate_tags"] = list(ty("B"));
			}
			object(fields)
		}
		("calls", _) => object(json!({"unit":{"const":"call"}})),
		("strings", _) => object(json!({
			"unit":{"const":"string"},"view":{"const":view},"encoding":{"const":"utf-8"},
			"granularity":match view {
				"summary" => choice("text"),
				"dynamic" => choice("history history_group"),
				_ => choice("static observed_readonly")
			}
		})),
		("cfg", _) => object(json!({
			"scanned_steps":ty("U"),"total_steps":ty("U"),"truncated":ty("boolean"),
			"unit":{"const":view},"tid":ty("N"),"call_id":ty("N"),"scope":choice("self inclusive"),
			"site_count":ty("U"),"block_count":ty("U"),"edge_count":ty("U"),"loop_count":ty("U"),"excluded_boundaries":ty("U")
		})),
		("stats", _) => stats(view),
		("diff", "path") => path(),
		("diff", "profile") => object(json!({
			"unit":{"const":"function_delta"},"right_source":ty("Source"),
			"changed":ty("U"),"unchanged":ty("U"),"unmatched":ty("U")
		})),
		("check", _) => check()?,
		("notes", _) => object(json!({"unit":{"const":view},"revision":ty("U")})),
		("index", _) => json!({"oneOf":[object(json!({
			"kind":{"const":"search"},"path":ty("string"),"version":ty("N"),"file_bytes":ty("U"),
			"origin_source_id":ty("string"),"indexed_steps":ty("U"),"blocks":ty("U"),
			"verified":ty("boolean"),"committed":ty("boolean")
		})),object(json!({
			"path":ty("string"),"archive_version":ty("N"),"file_bytes":ty("U"),"origin_source_id":ty("string"),
			"origin_check":choice("none metadata sha256"),"rebuilt":ty("boolean"),
			"embedded_symbols":ty("U"),
			"thread_count":ty("U"),"indexed_steps":ty("U"),"call_count":ty("U"),"notes_revision":nullable(ty("U")),
			"attachments":list(object(json!({
				"path":ty("string"),"status":choice("stored session_only unavailable"),"reason":nullable(ty("string"))
			}))),
			"verified":ty("boolean"),"committed":ty("boolean")
		}))]}),
		("split", _) => object(json!({
			"out_dir":ty("string"),"manifest_path":ty("string"),"file_count":ty("U"),
			"read_records":ty("U"),"non_snapshot_records":ty("U"),"vector_records":ty("U"),"snapshots":ty("U"),
			"limited":ty("boolean"),"source_integrity":ty("Integrity"),"verified":ty("boolean"),"committed":ty("boolean")
		})),
		("schema", _) => schema(),
		_ => object(json!({"unit":{"const":view}})),
	})
}
