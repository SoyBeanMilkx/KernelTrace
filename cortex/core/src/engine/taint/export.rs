use super::{Counts, Request, Scan, Stop};
use crate::engine::index::TraceIndex;
use crate::error::{CortexError, Result};
use serde::Serialize;
use serde_json::json;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::atomic::Ordering;
use tempfile::NamedTempFile;

#[derive(Clone, Copy, Serialize)]
pub struct Progress {
	pub scanned: u64,
	pub nodes: u64,
}

#[derive(Serialize)]
pub struct Summary {
	#[serde(flatten)]
	pub progress: Progress,
	pub stop: Stop,
	pub dependencies: Counts,
}

impl TraceIndex {
	pub fn export_slice(
		&self,
		path: &Path,
		request: Request,
		cancelled: impl Fn() -> bool,
		report: impl FnMut(Progress),
	) -> Result<Summary> {
		let (temp, summary) = self.stage_slice(path, request, cancelled, report)?;
		temp.persist(path).map_err(|e| e.error)?;
		Ok(summary)
	}

	pub fn stage_slice(
		&self,
		path: &Path,
		request: Request,
		cancelled: impl Fn() -> bool,
		mut report: impl FnMut(Progress),
	) -> Result<(NamedTempFile, Summary)> {
		if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) {
			return Err(CortexError::InvalidArg(
				"Choose a .json file for the slice".into(),
			));
		}
		if path.try_exists()? && same_file::is_same_file(path, &self.session_info().path)? {
			return Err(CortexError::InvalidArg("Output would overwrite the source trace".into()));
		}
		let check = || {
			if cancelled() || self.cancelled.load(Ordering::Relaxed) {
				Err(CortexError::InvalidArg("Slice export cancelled".into()))
			} else {
				Ok(())
			}
		};
		check()?;
		let mut scan = Scan::new(self, request.clone())?;
		let session = self.session_info();
		let anchor = self
			.rows(request.tid, request.step, 1, None)?
			.pop()
			.ok_or_else(|| CortexError::InvalidArg("Missing slice origin".into()))?;
		let header = json!({
			"format": "cortex.dynamic-data-slice", "version": 1, "criterion": request,
			"scope": "recorded value dependencies within one thread and invocation",
			"trace": Path::new(&session.path).file_name().and_then(|v| v.to_str()),
			"module": session.module_name, "module_base": format!("{:#x}", session.module_base),
			"capture": session.capture,
			"dropped_records": session.meta.as_ref().map(|m| m.dropped_records),
			"origin": { "step": anchor.step, "pc": format!("{:#x}", anchor.pc), "call_id": anchor.call_id,
				"invocation_id": anchor.invocation_id, "instruction": format!("{} {}", anchor.mnemonic, anchor.operands).trim_end() }
		});
		let directory = path
			.parent()
			.filter(|dir| !dir.as_os_str().is_empty())
			.unwrap_or(Path::new("."));
		let mut temp = NamedTempFile::new_in(directory)?;
		let mut writer = BufWriter::new(temp.as_file_mut());
		write!(writer, "{{\"header\":{header},\"nodes\":[")?;
		let mut progress = Progress { scanned: 0, nodes: 0 };
		let (stop, dependencies) = loop {
			check()?;
			let batch = scan.advance(self)?;
			progress.scanned += batch.scanned;
			for node in batch.nodes {
				if progress.nodes != 0 {
					writer.write_all(b",")?;
				}
				serde_json::to_writer(&mut writer, &node).map_err(std::io::Error::from)?;
				progress.nodes += 1;
			}
			report(progress);
			if let Some(stop) = batch.stop {
				break (stop, batch.summary);
			}
		};
		let summary = Summary { progress, stop, dependencies };
		writer.write_all(b"],\"summary\":")?;
		serde_json::to_writer(&mut writer, &summary).map_err(std::io::Error::from)?;
		writer.write_all(b"}\n")?;
		writer.flush()?;
		drop(writer);
		temp.as_file().sync_all()?;
		check()?;
		Ok((temp, summary))
	}
}
