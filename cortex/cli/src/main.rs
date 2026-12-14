mod api;
mod args;
mod render;

use std::env;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::process;
use tempfile::NamedTempFile;

use cortex_core::{DecodeOptions, KtrFile, build_call_graphs, split_invocations, stream_decode};

use crate::args::{Command, parse_args, print_usage};
use crate::render::{render_call_dot, render_call_tree, render_info, render_step};

fn output<T>(
	input: &Path,
	path: Option<&Path>,
	render: impl FnOnce(&mut dyn Write) -> Result<T, String>,
) -> Result<T, String> {
	let mut tmp = if let Some(path) = path {
		if path.try_exists().map_err(|e| e.to_string())?
			&& same_file::is_same_file(input, path).map_err(|e| e.to_string())?
		{
			return Err("Output would overwrite the source trace".into());
		}
		Some(NamedTempFile::new_in(path.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?)
	} else {
		None
	};
	let mut stdout = io::stdout().lock();
	let sink: &mut dyn Write = match &mut tmp {
		Some(file) => file,
		None => &mut stdout,
	};
	let mut writer = BufWriter::with_capacity(1 << 20, sink);
	let result = render(&mut writer)?;
	writer.flush().map_err(|e| e.to_string())?;
	drop(writer);
	if let (Some(file), Some(path)) = (tmp, path) {
		file.as_file().sync_all().map_err(|e| e.to_string())?;
		file.persist(path).map_err(|e| e.to_string())?;
	}
	Ok(result)
}

fn run(cmd: Command, prog: &str) -> Result<(), String> {
	match cmd {
		Command::Help => {
			print_usage(prog);
			Ok(())
		}
		Command::Info {
			input,
			show_maps,
			show_syms,
			json,
		} => {
			let ktr = KtrFile::open(&input).map_err(|e| e.to_string())?;
			let mut out = BufWriter::new(io::stdout().lock());
			if json {
				let info = ktr.session_info();
				let (capture, meta) = render::capture_json(&info);
				let mut data = serde_json::json!(info);
				data["capture"] = capture;
				data["meta"] = meta;
				data["total_steps"] = serde_json::json!(render::capture_steps(&info));
				let text = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?;
				writeln!(out, "{text}").map_err(|e| e.to_string())?;
			} else {
				render_info(&mut out, &ktr, show_maps, show_syms).map_err(|e| e.to_string())?;
			}
			out.flush().map_err(|e| e.to_string())?;
			Ok(())
		}
		Command::Decode {
			input,
			main_so,
			tid,
			invocation_id,
			start,
			limit,
			full_regs,
			out,
		} => {
			let mut ktr = KtrFile::open(&input).map_err(|e| e.to_string())?;
			if let Some(so) = main_so {
				ktr.attach_main_so(&so).map_err(|e| e.to_string())?;
			}
			let opts = DecodeOptions {
				tid,
				invocation_id,
				start_step: start,
				max_steps: limit,
				..DecodeOptions::default()
			};
			let count = output(&input, out.as_deref(), |mut writer| {
				stream_decode(&ktr, &opts, |step| {
					render_step(&mut writer, &step, full_regs)?;
					Ok(true)
				})
				.map_err(|e| e.to_string())
			})?;
			if out.is_some() {
				eprintln!("decoded {count} steps");
			}
			Ok(())
		}
		Command::Calls {
			input,
			main_so,
			tid,
			invocation_id,
			limit,
			max_depth,
			json,
			dot,
			out,
		} => {
			let mut ktr = KtrFile::open(&input).map_err(|e| e.to_string())?;
			if let Some(so) = main_so {
				ktr.attach_main_so(&so).map_err(|e| e.to_string())?;
			}
			let opts = DecodeOptions {
				tid,
				invocation_id,
				max_steps: limit,
				disassemble: false,
				..DecodeOptions::default()
			};
			let (processed, threads) = output(&input, out.as_deref(), |mut writer| {
				let (graphs, processed) = build_call_graphs(&ktr, &opts).map_err(|e| e.to_string())?;
				if json {
					serde_json::to_writer_pretty(&mut writer, &graphs).map_err(|e| e.to_string())?;
					writeln!(writer).map_err(|e| e.to_string())?;
				} else if dot {
					render_call_dot(&mut writer, &graphs).map_err(|e| e.to_string())?;
				} else {
					render_call_tree(&mut writer, &graphs, max_depth).map_err(|e| e.to_string())?;
				}
				Ok((processed, graphs.len()))
			})?;
			eprintln!("analyzed {processed} steps across {threads} threads");
			Ok(())
		}
		Command::Split {
			input,
			out_dir,
			limit,
		} => {
			let ktr = KtrFile::open(&input).map_err(|e| e.to_string())?;
			let entries = split_invocations(&ktr, &out_dir, limit).map_err(|e| e.to_string())?;
			for e in &entries {
				println!(
					"tid={} inv={} steps={} -> {}",
					e.tid, e.invocation_id, e.steps, e.path
				);
			}
			println!("split {} invocations", entries.len());
			Ok(())
		}
	}
}

fn main() {
	let args: Vec<String> = env::args().collect();
	if args.get(1).is_some_and(|arg| arg == "--api") {
		process::exit(api::run(&args[2..]));
	}
	let prog = args.first().map(String::as_str).unwrap_or("cortex");
	let cmd = match parse_args(&args) {
		Ok(c) => c,
		Err(msg) => {
			eprintln!("error: {msg}");
			print_usage(prog);
			process::exit(1);
		}
	};
	if let Err(msg) = run(cmd, prog) {
		eprintln!("error: {msg}");
		process::exit(1);
	}
}
