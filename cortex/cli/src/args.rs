use std::path::PathBuf;

pub enum Command {
	Info {
		input: PathBuf,
		show_maps: bool,
		show_syms: bool,
		json: bool,
	},
	Decode {
		input: PathBuf,
		main_so: Option<PathBuf>,
		tid: Option<u32>,
		invocation_id: Option<u32>,
		start: u64,
		limit: Option<u64>,
		full_regs: bool,
		out: Option<PathBuf>,
	},
	Calls {
		input: PathBuf,
		main_so: Option<PathBuf>,
		tid: Option<u32>,
		invocation_id: Option<u32>,
		limit: Option<u64>,
		max_depth: Option<u16>,
		json: bool,
		dot: bool,
		out: Option<PathBuf>,
	},
	Split {
		input: PathBuf,
		out_dir: PathBuf,
		limit: Option<u64>,
	},
	Help,
}

pub fn parse_args(args: &[String]) -> Result<Command, String> {
	if args.len() < 2 {
		return Ok(Command::Help);
	}
	match args[1].as_str() {
		"-h" | "--help" | "help" => Ok(Command::Help),
		"info" => parse_info(&args[2..]),
		"decode" => parse_decode(&args[2..]),
		"calls" => parse_calls(&args[2..]),
		"split" => parse_split(&args[2..]),
		other => Err(format!("unknown subcommand: {other}")),
	}
}

fn next_val<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
	*i += 1;
	args.get(*i)
		.map(String::as_str)
		.ok_or_else(|| format!("missing value for {flag}"))
}

fn parse_u32(val: &str, flag: &str) -> Result<u32, String> {
	val.parse::<u32>()
		.map_err(|_| format!("invalid integer for {flag}: {val}"))
}

fn parse_u64(val: &str, flag: &str) -> Result<u64, String> {
	val.parse::<u64>()
		.map_err(|_| format!("invalid integer for {flag}: {val}"))
}

fn parse_info(args: &[String]) -> Result<Command, String> {
	let mut input: Option<PathBuf> = None;
	let mut show_maps = false;
	let mut show_syms = false;
	let mut json = false;
	let mut i = 0;

	while i < args.len() {
		match args[i].as_str() {
			"--maps" => show_maps = true,
			"--syms" => show_syms = true,
			"--json" => json = true,
			flag if flag.starts_with('-') => return Err(format!("unknown option: {flag}")),
			path => {
				if input.is_some() {
					return Err(format!("unexpected positional arg: {path}"));
				}
				input = Some(PathBuf::from(path));
			}
		}
		i += 1;
	}

	let input = input.ok_or_else(|| "missing <input.ktr>".to_string())?;
	Ok(Command::Info {
		input,
		show_maps,
		show_syms,
		json,
	})
}

fn parse_decode(args: &[String]) -> Result<Command, String> {
	let mut input: Option<PathBuf> = None;
	let mut main_so: Option<PathBuf> = None;
	let mut tid: Option<u32> = None;
	let mut invocation_id: Option<u32> = None;
	let mut start = 0u64;
	let mut limit: Option<u64> = None;
	let mut full_regs = false;
	let mut out: Option<PathBuf> = None;
	let mut i = 0;

	while i < args.len() {
		match args[i].as_str() {
			"--so" => main_so = Some(PathBuf::from(next_val(args, &mut i, "--so")?)),
			"--tid" => tid = Some(parse_u32(next_val(args, &mut i, "--tid")?, "--tid")?),
			"--inv" => {
				invocation_id = Some(parse_u32(next_val(args, &mut i, "--inv")?, "--inv")?)
			}
			"--start" => start = parse_u64(next_val(args, &mut i, "--start")?, "--start")?,
			"--limit" => limit = Some(parse_u64(next_val(args, &mut i, "--limit")?, "--limit")?),
			"--full-regs" => full_regs = true,
			"--out" | "-o" => out = Some(PathBuf::from(next_val(args, &mut i, "--out")?)),
			flag if flag.starts_with('-') => return Err(format!("unknown option: {flag}")),
			path => {
				if input.is_some() {
					return Err(format!("unexpected positional arg: {path}"));
				}
				input = Some(PathBuf::from(path));
			}
		}
		i += 1;
	}

	let input = input.ok_or_else(|| "missing <input.ktr>".to_string())?;
	Ok(Command::Decode {
		input,
		main_so,
		tid,
		invocation_id,
		start,
		limit,
		full_regs,
		out,
	})
}

fn parse_calls(args: &[String]) -> Result<Command, String> {
	let mut input: Option<PathBuf> = None;
	let mut main_so: Option<PathBuf> = None;
	let mut tid: Option<u32> = None;
	let mut invocation_id: Option<u32> = None;
	let mut limit: Option<u64> = None;
	let mut max_depth: Option<u16> = None;
	let mut json = false;
	let mut dot = false;
	let mut out: Option<PathBuf> = None;
	let mut i = 0;

	while i < args.len() {
		match args[i].as_str() {
			"--so" => main_so = Some(PathBuf::from(next_val(args, &mut i, "--so")?)),
			"--tid" => tid = Some(parse_u32(next_val(args, &mut i, "--tid")?, "--tid")?),
			"--inv" => {
				invocation_id = Some(parse_u32(next_val(args, &mut i, "--inv")?, "--inv")?)
			}
			"--limit" => limit = Some(parse_u64(next_val(args, &mut i, "--limit")?, "--limit")?),
			"--max-depth" => {
				let d = parse_u32(next_val(args, &mut i, "--max-depth")?, "--max-depth")?;
				max_depth = Some(d.min(u16::MAX as u32) as u16);
			}
			"--json" => json = true,
			"--dot" => dot = true,
			"--out" | "-o" => out = Some(PathBuf::from(next_val(args, &mut i, "--out")?)),
			flag if flag.starts_with('-') => return Err(format!("unknown option: {flag}")),
			path => {
				if input.is_some() {
					return Err(format!("unexpected positional arg: {path}"));
				}
				input = Some(PathBuf::from(path));
			}
		}
		i += 1;
	}

	let input = input.ok_or_else(|| "missing <input.ktr>".to_string())?;
	Ok(Command::Calls {
		input,
		main_so,
		tid,
		invocation_id,
		limit,
		max_depth,
		json,
		dot,
		out,
	})
}

fn parse_split(args: &[String]) -> Result<Command, String> {
	let mut input: Option<PathBuf> = None;
	let mut out_dir: Option<PathBuf> = None;
	let mut limit: Option<u64> = None;
	let mut i = 0;

	while i < args.len() {
		match args[i].as_str() {
			"--out-dir" | "-o" => {
				out_dir = Some(PathBuf::from(next_val(args, &mut i, "--out-dir")?))
			}
			"--limit" => limit = Some(parse_u64(next_val(args, &mut i, "--limit")?, "--limit")?),
			flag if flag.starts_with('-') => return Err(format!("unknown option: {flag}")),
			path => {
				if input.is_some() {
					return Err(format!("unexpected positional arg: {path}"));
				}
				input = Some(PathBuf::from(path));
			}
		}
		i += 1;
	}

	let input = input.ok_or_else(|| "missing <input.ktr>".to_string())?;
	let out_dir = out_dir.unwrap_or_else(|| PathBuf::from("split_out"));
	Ok(Command::Split {
		input,
		out_dir,
		limit,
	})
}

pub fn print_usage(prog: &str) {
	eprintln!(
		"Usage:\n  \
		{prog} info <input.ktr> [--maps] [--syms] [--json]\n  \
		{prog} decode <input.ktr> [--tid <tid>] [--inv <id>] [--start <N>] [--limit <N>]\n        \
		[--so <main.so>] [--full-regs] [--out <file.txt>]\n  \
		{prog} calls <input.ktr> [--tid <tid>] [--inv <id>] [--limit <N>] [--so <main.so>]\n        \
		[--max-depth <N>] [--json | --dot] [--out <file>]\n  \
		{prog} split <input.ktr> [--out-dir <dir>] [--limit <N>]\n\n  \
		{prog} --api 1 schema [--command <name>] [--part args|result|errors]\n  \
		{prog} --api 1 <command> <input.ktr|input.atr> [options]"
	);
}
