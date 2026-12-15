use super::*;
use cortex_core::engine::index::TRACE_PAGE_SIZE;
use cortex_core::format::KTRACE_FILE_VERSION_V2;
use cortex_core::format::writer::write_subset_trailer;
use mapping::Header;
use std::collections::{BTreeMap, HashMap};
use std::fs::OpenOptions;
use std::io::{BufWriter, ErrorKind, Write};

pub(in crate::api) fn target<'a>(q: &'a Query, key: &str) -> Result<(&'a Path, &'a Path)> {
	let path = Path::new(q.s(key).ok_or_else(|| invalid("Missing destination"))?);
	if path.file_name().is_none() {
		return Err(invalid("Expected a new file or directory"));
	}
	let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
	vacant(path)?;
	Ok((path, parent))
}

fn vacant(path: &Path) -> Result<()> {
	match path.symlink_metadata() {
		Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
		Err(e) => Err(e.into()),
		Ok(_) => {
			Err(error("OUTPUT_EXISTS", "Destination already exists").details(json!({"path":path, "committed":false})))
		}
	}
}

fn verify_book(index: &TraceIndex, q: &Query) -> Result<()> {
	let book = index.notebook()?;
	for mark in &book.marks {
		q.check()?;
		let rows = index.steps(mark.tid, (mark.step / TRACE_PAGE_SIZE as u64) as usize)?;
		if !rows.iter().any(|row| row.step == mark.step && row.call_id == mark.call) {
			return Err(error("SOURCE_MISMATCH", "Cannot relocate annotation in rebuilt index")
				.details(json!({"tid":mark.tid,"step":mark.step.to_string(),"call_id":mark.call})));
		}
	}
	if !book.aliases.is_empty() {
		let mut missing = BTreeMap::new();
		for alias in &book.aliases {
			let address = u64::from_str_radix(alias.address.trim_start_matches("0x"), 16)
				.map_err(|_| error("SOURCE_MISMATCH", "Invalid alias address"))?;
			missing.insert((&alias.module, alias.relative, address), alias);
		}
		for thread in index.status().threads {
			q.check()?;
			for (i, node) in index.nodes(thread.tid)?.iter().enumerate() {
				if i.is_multiple_of(4096) {
					q.check()?;
				}
				let target = node.target_offset.unwrap_or(node.target_va);
				missing.remove(&(&node.module, node.target_offset.is_some(), target));
				if missing.is_empty() {
					return Ok(());
				}
			}
		}
		if let Some(alias) = missing.values().next() {
			return Err(error("SOURCE_MISMATCH", "Cannot relocate alias in rebuilt index")
				.details(json!({"module":alias.module, "address":alias.address})));
		}
	}
	Ok(())
}

pub(super) fn index(ctx: &Context, q: &Query) -> Result<Page> {
	let (path, dir) = target(q, "out")?;
	let input = ctx.reader()?;
	let rebuilt = !ctx.is_ktr();
	let ktr = input.ktr().ok_or_else(|| invalid("Input is already ATR v5"))?;
	let origin = Context::open(ktr.path.clone(), Vec::new(), None, None, None)?;
	let input = ctx.index()?;
	q.check()?;
	if rebuilt {
		verify_book(input, q)?;
	}
	let temp = tempfile::Builder::new().suffix(".atr").tempfile_in(dir)?.into_temp_path();
	cancel::watch(input, q.deadline, || input.save_atr(&temp))?;
	let size = temp.metadata()?.len();
	let expected = input.status().threads;
	let book = input.notebook()?;
	{
		let saved = TraceIndex::open_atr(&temp)?;
		cancel::watch(&saved, q.deadline, || saved.prepare())?;
		let status = saved.status();
		if saved.archive_version() != Some(5)
			|| input.embedded_symbols().filter(|s| !s.is_empty()) != saved.embedded_symbols().filter(|s| !s.is_empty())
			|| input.supplemental_symbols() != saved.supplemental_symbols()
			|| serde_json::to_value(&status.threads)? != serde_json::to_value(&expected)?
			|| saved.session_info().capture != input.session_info().capture
			|| serde_json::to_value(saved.notebook()?)? != serde_json::to_value(&book)? {
			return Err(error("CORRUPT_INPUT", "Saved index verification failed"));
		}
	}
	let main = ctx.main_image(&input.session_info().module_name);
	let attachments: Vec<_> = ctx
		.so
		.iter()
		.enumerate()
		.map(|(i, path)| {
			if Some(i) == main {
				json!({"path":path, "status":"stored", "reason":null})
			} else if input.supplemental_symbols().get(&context::module_name(path)).is_some() {
				json!({"path":path, "status":"stored", "reason":"symbols_only"})
			} else {
				json!({"path":path, "status":"session_only", "reason":"only_main_image_stored"})
			}
		})
		.collect();
	let steps = expected.iter().map(|t| t.step_count).sum::<u64>();
	let calls = expected.iter().map(|t| u64::from(t.call_count)).sum::<u64>();
	let page = Page::new(json!({
		"path":path, "archive_version":5, "file_bytes":size.to_string(), "origin_source_id":origin.source()["source_id"],
		"origin_check":if rebuilt {"metadata"} else {"none"}, "rebuilt":rebuilt,
		"thread_count":expected.len().to_string(), "indexed_steps":steps.to_string(), "call_count":calls.to_string(),
		"embedded_symbols":input.embedded_symbols().map_or(0, |s| s.tables().map(|t|t.len()).sum::<usize>()).to_string(),
		"notes_revision":book.revision.to_string(), "attachments":attachments, "verified":true, "committed":true
	}));
	q.preflight(ctx, &page)?;
	origin.check()?;
	temp.persist_noclobber(path).map_err(|e| e.error)?;
	Ok(page)
}

type Key = (u32, u32);

#[derive(Default, PartialEq, Eq)]
struct Totals {
	steps: u64,
	snaps: u64,
	vectors: u64,
}

impl Totals {
	fn push(&mut self, header: Header) {
		if header.vector() {
			self.vectors += 1;
		} else if header.snapshot() {
			self.snaps += 1;
		} else {
			self.steps += 1;
		}
	}

	fn raw(&self) -> u64 {
		self.steps + self.snaps + self.vectors
	}
}

fn filename((tid, inv): Key) -> String {
	format!("tid-{tid}-inv-{inv}.ktr")
}

#[derive(Default)]
struct Groups {
	sizes: BTreeMap<Key, Totals>,
	files: HashMap<Key, BufWriter<File>>,
	read: Totals,
	limited: bool,
}

impl Groups {
	fn flush(&mut self) -> std::io::Result<()> {
		for (_, mut writer) in self.files.drain() {
			writer.flush()?;
		}
		Ok(())
	}

	fn write(&mut self, dir: &Path, header: &[u8], record: Header, bytes: &[u8]) -> std::io::Result<()> {
		let key = (record.tid, record.invocation);
		if self.files.len() == 64 && !self.files.contains_key(&key) {
			self.flush()?;
		}
		let size = self.sizes.entry(key).or_default();
		let writer = match self.files.entry(key) {
			std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
			std::collections::hash_map::Entry::Vacant(e) => {
				let file = OpenOptions::new().append(true).create_new(size.raw() == 0).open(dir.join(filename(key)))?;
				let mut writer = BufWriter::with_capacity(65536, file);
				if size.raw() == 0 {
					writer.write_all(header)?;
				}
				e.insert(writer)
			}
		};
		writer.write_all(bytes)?;
		size.push(record);
		self.read.push(record);
		Ok(())
	}

	fn collect(&mut self, ktr: &KtrFile, q: &Query, dir: &Path) -> Result<Option<range::Selection>> {
		let mut header = [0; KTRACE_HEADER_SIZE];
		File::open(&ktr.path)?.read_exact(&mut header)?;
		header[4..8].copy_from_slice(&KTRACE_FILE_VERSION_V2.to_le_bytes());
		self.limited = ktr.trailer.capture.subset.as_ref().is_some_and(|s| s.limited);
		let tid = q.n("tid");
		if q.u("start").is_some() || q.u("end").is_some() {
			let tid = tid.ok_or_else(|| invalid("A logical range requires --tid"))?;
			let selected = range::copy(ktr, q, tid, |row, bytes| self.write(dir, &header, row, bytes))?;
			self.limited |= selected.limited;
			if selected.end - selected.start != self.read.steps {
				return Err(error("CORRUPT_INPUT", "Incomplete logical step range"));
			}
			self.flush()?;
			return Ok(Some(selected));
		}
		let limit = q.u("max_input_steps");
		let mut stream = ktr.record_stream()?;
		let mut raw = 0u64;
		while stream.position() < ktr.records_end {
			if raw.is_multiple_of(4096) {
				q.check()?;
			}
			let at = stream.position();
			let result = stream.read_record(|bytes, _| -> Result<bool> {
				let record = Header::read(bytes);
				if tid.is_some_and(|id| id != record.tid) {
					self.limited = true;
					return Ok(true);
				}
				if !record.auxiliary() && limit == Some(self.read.steps) {
					return Ok(false);
				}
				self.write(dir, &header, record, bytes)?;
				Ok(true)
			}).map_err(|e| corrupt(e, raw, at))?;
			raw += 1;
			if !result.transpose()?.unwrap_or(false) {
				self.limited = true;
				break;
			}
		}
		if let Some(tid) = tid && self.read.raw() == 0 {
			return Err(error("NOT_FOUND", "Unknown thread").details(json!({"tid":tid})));
		}
		self.flush()?;
		Ok(None)
	}
}

fn prepare(ctx: &Context, q: &Query, dir: &Path, path: &Path) -> Result<Page> {
	let ktr = ctx.ktr()?;
	let mut groups = Groups::default();
	let selected = groups.collect(ktr, q, dir)?;
	let integrity = ktr.trailer.capture.source_integrity();
	let id = ctx.source()["source_id"].clone();
	let mut manifest = BufWriter::new(File::create_new(dir.join("manifest.jsonl"))?);
	let mut verified = Totals::default();
	let mut unlinked = 0;
	for (&key, size) in &groups.sizes {
		q.check()?;
		let name = filename(key);
		let file = dir.join(&name);
		let mut out = OpenOptions::new().append(true).open(&file)?;
		let offset = out.metadata()?.len();
		write_subset_trailer(&mut out, ktr, offset, size.steps, groups.limited)?;
		out.sync_all()?;
		drop(out);
		let child = KtrFile::open(&file)?;
		let (steps, vectors, snaps, missing) = mapping::verify(&child, q, key)?;
		if steps != size.steps || snaps != size.snaps || vectors != size.vectors
			|| !child.trailer.capture.subset.as_ref().is_some_and(|s| {
				s.steps == steps && s.limited == groups.limited && s.source_integrity == integrity
			}) {
			return Err(error("CORRUPT_INPUT", "Split verification failed").details(json!({"path":file})));
		}
		verified.steps += steps;
		verified.snaps += snaps;
		verified.vectors += vectors;
		unlinked += missing;
		let row = json!({
			"schema_version":1,"source_id":id,"path":name,"tid":key.0,"invocation_id":key.1,
			"raw_records":size.raw().to_string(),"non_snapshot_records":(steps + vectors).to_string(),
			"vector_records":vectors.to_string(),
			"snapshots":size.snaps.to_string(),"file_bytes":child.file_bytes.to_string(),
			"limited":groups.limited,"source_integrity":integrity
		});
		writeln!(manifest, "{row}")?;
	}
	manifest.flush()?;
	manifest.get_ref().sync_all()?;
	if groups.read != verified {
		return Err(error("CORRUPT_INPUT", "Split record totals do not match"));
	}
	let mut page = Page::new(json!({
		"out_dir":path, "manifest_path":path.join("manifest.jsonl"), "file_count":groups.sizes.len().to_string(),
		"read_records":verified.raw().to_string(), "non_snapshot_records":(verified.steps + verified.vectors).to_string(),
		"vector_records":verified.vectors.to_string(),
		"snapshots":verified.snaps.to_string(),"limited":groups.limited,"source_integrity":integrity,
		"verified":true,"committed":true
	}));
	if let Some(selected) = selected {
		if selected.unlinked != unlinked {
			return Err(error("CORRUPT_INPUT", "Snapshot associations changed after re-indexing"));
		}
		selected.report(&mut page);
	} else if unlinked != 0 {
		page.warnings.push(json!({
			"code":"SNAPSHOT_LINK_UNAVAILABLE","message":"Snapshot bytes preserved without a verified step",
			"count":unlinked.to_string()
		}));
	}
	Ok(page)
}

fn commit(dir: &Path, path: &Path) -> std::io::Result<()> {
	#[cfg(any(target_os = "linux", target_os = "android"))] {
		use rustix::fs::{CWD, RenameFlags, renameat_with};
		Ok(renameat_with(CWD, dir, CWD, path, RenameFlags::NOREPLACE)?)
	}
	#[cfg(not(any(target_os = "linux", target_os = "android")))]
	std::fs::rename(dir, path)
}

pub(super) fn split(ctx: &Context, q: &Query) -> Result<Page> {
	let (path, parent) = target(q, "out_dir")?;
	let temp = tempfile::tempdir_in(parent)?;
	let work = || {
		let page = prepare(ctx, q, temp.path(), path)?;
		q.preflight(ctx, &page)?;
		vacant(path)?;
		commit(temp.path(), path)?;
		Ok(page)
	};
	let result: Result<Page> = work();
	if result.is_ok() {
		let _ = temp.keep();
	} else {
		let residual = temp.path().to_owned();
		if let Err(e) = temp.close() {
			return Err(error("IO_ERROR", e).details(json!({"path":residual, "committed":false})));
		}
	}
	result
}
