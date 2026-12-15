use super::TraceIndex;
use crate::error::Result;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::engine) struct Open {
	pub step: u64,
	pub path: u64,
}

pub(super) enum Change {
	Open(i32, u64),
	Dup(i32, i32),
	Close(i32),
	CloseRange(u32, u32),
}

impl Change {
	pub fn parse(name: &str, [a, b, c, _]: [u64; 4], result: u64) -> Option<Self> {
		let fd = result as i32;
		if fd < 0 {
			return None;
		}
		Some(match name {
			"open" | "open64" | "open_2" | "creat" | "creat64" => Self::Open(fd, a),
			"openat" | "openat64" | "openat_2" | "openat2" => Self::Open(fd, b),
			"dup" | "dup2" | "dup3" => Self::Dup(a as i32, fd),
			"fcntl" | "fcntl64" if matches!(b as i32, 0 | 1030) => Self::Dup(a as i32, fd),
			"close" if fd == 0 => Self::Close(a as i32),
			"close_range" if fd == 0 && c & 4 == 0 => Self::CloseRange(a as u32, b as u32),
			"socket" | "accept" | "accept4" | "eventfd" | "eventfd2" | "memfd_create"
			| "epoll_create" | "epoll_create1" | "timerfd_create" => Self::Close(fd),
			_ => return None,
		})
	}
}

#[derive(Default)]
pub(super) struct Descriptors(BTreeMap<i32, Vec<(u64, Option<Open>)>>);

impl Descriptors {
	fn lookup(&self, fd: i32, start: u64, step: u64) -> Option<Open> {
		let history = self.0.get(&fd)?;
		let end = history.partition_point(|&(at, _)| at <= step);
		let open = history[..end].last()?.1?;
		(open.step >= start).then_some(open)
	}

	pub fn apply(&mut self, change: Change, start: u64, step: u64) {
		let (fd, open) = match change {
			Change::Open(fd, path) => (fd, Some(Open { step: step - 1, path })),
			Change::Dup(src, dst) => (dst, self.lookup(src, start, step - 1)),
			Change::Close(fd) => (fd, None),
			Change::CloseRange(lo, hi) => {
				for (&fd, history) in &mut self.0 {
					if (lo..=hi).contains(&(fd as u32)) && history.last().is_some_and(|v| v.1.is_some()) {
						history.push((step, None));
					}
				}
				return;
			}
		};
		if open != self.lookup(fd, start, step - 1) {
			self.0.entry(fd).or_default().push((step, open));
		}
	}
}

impl TraceIndex {
	pub(in crate::engine) fn file_origin(&self, tid: u32, step: u64, fd: i32) -> Result<Option<Open>> {
		let data = self.workspace()?;
		let Some(thread) = data.threads.get(&tid) else { return Ok(None) };
		let files = &thread.effects(data, tid)?.files;
		Ok(files.lookup(fd, thread.segment_start(step), step))
	}
}
