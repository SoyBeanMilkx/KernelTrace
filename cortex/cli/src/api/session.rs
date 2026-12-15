use super::*;
use std::time::{Duration, Instant};

#[cfg(unix)]
fn peak_rss() -> Option<u64> {
	let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
	if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
		return None;
	}
	let size = unsafe { usage.assume_init() }.ru_maxrss as u64;
	Some(if cfg!(target_vendor = "apple") { size } else { size * 1024 })
}

#[cfg(not(unix))]
fn peak_rss() -> Option<u64> {
	None
}

pub(super) fn run(ctx: &Context, q: &Query) -> Result<Page> {
	let view = q.view("status");
	if view == "prepare" {
		ctx.index()?;
	}
	let closing = view == "close";
	Ok(Page::new(json!({
		"state":if closing { "closed" } else if ctx.built.get() { "ready" } else { "open" },
		"backend":ctx.backend(),"archive_cache":ctx.reuse.get(),
		"peak_rss_bytes":peak_rss().map(|v|v.to_string()),"pid":std::process::id()
	})))
}

pub(super) struct Timing {
	started: Instant,
	open: Duration,
	warm: bool,
}

fn micros(d: Duration) -> u64 {
	d.as_micros() as u64
}

impl Timing {
	pub fn begin(ctx: Option<&Context>, q: &Query) -> Self {
		let warm = ctx.is_some_and(|c| c.built.get());
		Self { started:q.started, open:q.started.elapsed(), warm }
	}

	pub fn report(&mut self, ctx: Option<&Context>, q: &Query, bytes: usize, encode: Duration, output: Duration) {
		let elapsed = self.started.elapsed();
		let serialize = encode + q.row_time.replace(Duration::ZERO);
		let load: Duration = ctx.into_iter().chain(ctx.and_then(|c|c.other.as_deref()))
			.map(|c|c.load_time.replace(Duration::ZERO)).sum();
		let query = elapsed.saturating_sub(load + serialize + self.open + output);
		let _ = writeln!(io::stderr(), "{}", json!({
			"event":"metrics","command":q.cmd,"id":q.id,"continued":!q.pos.is_null(),
			"backend":ctx.map(Context::backend),"archive_cache":ctx.map(|c| c.reuse.get()),
			"index_ready_at_start":self.warm,"peak_rss_bytes":peak_rss().map(|n| n.to_string()),
			"ktr_build":ctx.filter(|_| !self.warm).and_then(Context::build_times),
			"open_us":micros(self.open),"index_us":micros(load),"query_us":micros(query),"output_us":micros(output),
			"serialize_us":micros(serialize),"total_us":micros(elapsed),"response_bytes":bytes
		}));
		self.warm = ctx.is_some_and(|c| c.built.get());
		self.open = Duration::ZERO;
		self.started = Instant::now();
	}
}
