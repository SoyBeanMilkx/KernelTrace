use super::*;
mod labels;
mod reuse;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cortex_core::format::KTRACE_FILE_MAGIC;
use cortex_core::format::elf::{MainSoSymbols, StaticImage};
use cortex_core::model::ResolvedAddr;
use sha2::{Digest, Sha256};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::time::SystemTime;

pub(super) fn digest(value: &[u8]) -> String {
	URL_SAFE_NO_PAD.encode(Sha256::digest(value))
}

#[derive(PartialEq, Eq, Debug)]
struct Stamp {
	path: PathBuf,
	bytes: u64,
	modified: SystemTime,
	created: Option<SystemTime>,
}

impl Stamp {
	fn read(path: &Path) -> Result<Self> {
		let meta = fs::metadata(path)?;
		if !meta.is_file() {
			return Err(invalid("Expected a regular file"));
		}
		Ok(Self {
			path: path.canonicalize()?,
			bytes: meta.len(),
			modified: meta.modified()?,
			created: meta.created().ok(),
		})
	}
}

pub(super) struct Context {
	pub path: PathBuf,
	pub other: Option<Box<Context>>,
	pub so: Vec<PathBuf>,
	pub symbol_source: Option<PathBuf>,
	symbol_map: Option<PathBuf>,
	pub physical: OnceCell<physical::Mapping>,
	pub taint: RefCell<Option<analysis::TaintScan>>,
	pub analysis_cache: RefCell<Option<analysis::Cache>>,
	pub ranked_calls: Selection<(u32, u32)>,
	pub summaries: Selection<catalog::Summary>,
	pub histories: Selection<catalog::Group>,
	pub inventory: OnceCell<cortex_core::engine::inventory::Inventory>,
	pub directory: OnceCell<Option<accelerator::Directory>>,
	pub candidates: RefCell<Option<accelerator::Candidates>>,
	pub steps: RefCell<Option<logical::Block>>,
	pub boundaries: RefCell<logical::Boundaries>,
	pub memory_address: RefCell<Option<(String, cortex_core::engine::memory::address::Resolution)>>,
	pub deadline: Cell<Option<std::time::Instant>>,
	stamps: Vec<Stamp>,
	origin: OnceCell<Stamp>,
	pub identity: String,
	signature: String,
	magic: [u8; 8],
	reader: OnceCell<TraceIndex>,
	attached: OnceCell<Vec<MainSoSymbols>>,
	bases: OnceCell<HashMap<String, u64>>,
	pub built: Cell<bool>,
	pub reuse: Cell<&'static str>,
	cached_atr: OnceCell<(Stamp, TraceIndex)>,
	pub load_time: Cell<std::time::Duration>,
	pub progress: RefCell<Option<Value>>,
}

pub(super) fn cached<T>(cell: &OnceCell<T>, init: impl FnOnce() -> Result<T>) -> Result<&T> {
	if let Some(value) = cell.get() {
		return Ok(value);
	}
	let value = init()?;
	Ok(cell.get_or_init(|| value))
}

#[derive(Default)]
pub(super) struct Selection<T>(RefCell<Option<(String, Vec<T>)>>);

impl<T> Selection<T> {
	pub fn rows(&self, q: &Query, build: impl FnOnce() -> Result<Vec<T>>) -> Result<std::cell::Ref<'_, [T]>> {
		let mut cache = self.0.borrow_mut();
		if cache.as_ref().is_none_or(|(key, _)| *key != q.key) {
			*cache = None;
			let rows = build()?;
			q.check()?;
			*cache = Some((q.key.clone(), rows));
		}
		drop(cache);
		Ok(std::cell::Ref::map(self.0.borrow(), |v| v.as_ref().unwrap().1.as_slice()))
	}
}

impl Context {
	pub fn open(path: PathBuf, so: Vec<PathBuf>, other: Option<PathBuf>, symbol_source: Option<PathBuf>, symbol_map: Option<PathBuf>) -> Result<Self> {
		let mut magic = [0; 8];
		let stamps = std::iter::once(&path)
			.chain(&so)
			.chain(&symbol_source)
			.chain(&symbol_map)
			.map(|file| Stamp::read(file).map_err(|e| e.details(json!({"path":file}))))
			.collect::<Result<Vec<_>>>()?;
		let identity = digest(format!("{:?}", stamps[0]).as_bytes());
		let signature = digest(format!("cortex-v1-2/{stamps:?}").as_bytes());
		let count = stamps[0].bytes.min(8) as usize;
		File::open(&path)?.read_exact(&mut magic[..count])?;
		let other = other.map(|p| Self::open(p, Vec::new(), None, None, None).map(Box::new)).transpose()?;
		Ok(Self {
			path,
			other,
			symbol_source,
			symbol_map,
			so,
			magic,
			identity,
			signature,
			stamps,
			origin: OnceCell::new(),
			physical: OnceCell::new(),
			analysis_cache: RefCell::new(None),
			ranked_calls: Selection::default(),
			summaries: Selection::default(),
			histories: Selection::default(),
			taint: RefCell::new(None),
			inventory: OnceCell::new(),
			directory: OnceCell::new(),
			candidates: RefCell::new(None),
			reader: OnceCell::new(),
			attached: OnceCell::new(),
			bases: OnceCell::new(),
			built: Cell::new(false),
			reuse: Cell::new("off"),
			cached_atr: OnceCell::new(),
			load_time: Cell::default(),
			progress: RefCell::default(),
			steps: RefCell::new(None),
			memory_address: RefCell::new(None),
			boundaries: RefCell::default(),
			deadline: Cell::new(None),
		})
	}

	pub fn check(&self) -> Result<()> {
		let inputs = std::iter::once(&self.path).chain(&self.so).chain(&self.symbol_source).chain(&self.symbol_map).zip(&self.stamps);
		let archive = self.cached_atr.get().map(|(s, _)| (&s.path, s));
		for (path, old) in inputs.chain(self.origin.get().map(|s| (&s.path, s))).chain(archive) {
			if !Stamp::read(path).is_ok_and(|new| &new == old) {
				return Err(error("SOURCE_CHANGED", "Input changed since opening").details(json!({"path":old.path})));
			}
		}
		if let Some(other) = &self.other {
			other.check()?;
		}
		Ok(())
	}

	fn trace_id(&self) -> String {
		match self.origin.get() {
			None => self.signature.clone(),
			Some(s) => digest(format!("{}/{s:?}", self.signature).as_bytes()),
		}
	}

	pub fn signature(&self, q: &Query) -> String {
		if q.view("") == "bytes" {
			return self.identity.clone();
		}
		let mut key = self.trace_id();
		if q.flag("use_other")
			&& let Some(other) = &self.other {
			key.push(':');
			key.push_str(&other.trace_id());
		}
		key
	}

	pub fn is_ktr(&self) -> bool {
		self.magic[..4] == KTRACE_FILE_MAGIC.to_le_bytes()
	}

	pub fn right(&self, q: &Query) -> Result<&Self> {
		if !q.flag("use_other") {
			return Ok(self);
		}
		let other = self.other.as_deref().ok_or_else(|| error("SOURCE_REQUIRED", "Specify --other or pass other in the diff request"))?;
		Ok(if self.identity == other.identity { self } else { other })
	}

	pub fn source(&self) -> Value {
		let (kind, version) = if self.is_ktr() {
			("ktr", Some(u32::from_le_bytes(self.magic[4..].try_into().unwrap())))
		} else if let Some(version) = self.reader.get().and_then(TraceIndex::archive_version) {
			("atr", Some(u32::from(version)))
		} else {
			("unknown", None)
		};
		json!({
			"kind":kind, "version":version, "source_id":self.identity,
			"trace_id":(self.built.get() || self.directory.get().is_some_and(Option::is_some)).then(|| self.trace_id()),
			"identity_basis":"metadata", "file_bytes":self.stamps[0].bytes.to_string()
		})
	}

	pub fn images(&self) -> Result<&[MainSoSymbols]> {
		Ok(cached(&self.attached, || {
			self.so
				.iter()
				.map(|p| {
					let image = MainSoSymbols::load_file(p, &module_name(p))?;
					if image.static_segments.segments().next().is_none() {
						return Err(invalid("SO has no file-backed load segments").details(json!({"path":p})));
					}
					Ok(image)
				})
				.collect()
		})?)
	}

	pub fn image(&self, module: &str) -> Result<&StaticImage> {
		let images = self.images()?;
		self.so
			.iter()
			.zip(images)
			.find(|(p, _)| p.as_path() == Path::new(module) || module_name(p) == basename(module))
			.map(|(_, image)| &image.static_segments)
			.ok_or_else(|| error("NOT_FOUND", "No attached image for this module"))
	}

	pub(super) fn main_image(&self, name: &str) -> Option<usize> {
		self.so.iter().position(|p| p.file_name().and_then(|s| s.to_str()) == Some(basename(name)))
	}

	pub fn symbol_images(&self) -> Result<impl Iterator<Item = (&MainSoSymbols, Option<&Path>)>> {
		let index = self.reader()?;
		let main = index.archived_main_so().filter(|_| self.main_image(&index.session_info().module_name).is_none());
		let attached = self.images()?.iter().zip(self.so.iter().map(|p| Some(p.as_path())));
		Ok(attached.chain(main.map(|image| (image, None))))
	}

	pub fn symbol_count(&self) -> Result<Option<usize>> {
		let index = self.reader()?;
		let embedded = index.embedded_symbols();
		let supplements = index.supplemental_symbols();
		let saved = embedded.into_iter().flat_map(|s| s.tables()).filter(|t| supplements.get(&t.so_name).is_none())
			.chain(supplements.tables().filter(|t| self.main_image(&t.so_name).is_none()))
			.map(|t| t.len()).sum::<usize>();
		let extra = self.symbol_images()?.map(|(image, _)| {
			image.plt_stubs.len() + image.functions.as_ref().map_or(0, |t| t.len())
		}).sum::<usize>();
		Ok((embedded.is_some() || extra > 0 || !self.so.is_empty()).then_some(saved + extra))
	}

	pub fn module_bases(&self) -> Result<&HashMap<String, u64>> {
		cached(&self.bases, || {
			let index = self.open_reader()?;
			let mut bases = HashMap::<String, u64>::new();
			for m in index.map_regions() {
				let path = m.path.trim_end_matches(" (deleted)");
				if !path.starts_with('/') {
					continue;
				}
				let base = m.start.saturating_sub(m.file_offset);
				bases.entry(path.to_owned()).and_modify(|b| *b = (*b).min(base)).or_insert(base);
			}
			for m in index.map_regions() {
				let path = m.path.trim_end_matches(" (deleted)");
				if let Some(&base) = bases.get(path) {
					bases.entry(module_name(Path::new(path))).or_insert(base);
				}
			}
			let main = index.session_info();
			bases.insert(main.module_name.clone(), main.module_base);
			bases.insert(basename(&main.module_name).to_owned(), main.module_base);
			Ok(bases)
		})
	}

	pub fn reader(&self) -> Result<&TraceIndex> {
		let index = self.open_reader()?;
		if let Some(path) = &self.symbol_map && !index.has_session_aliases() {
			index.set_session_aliases(labels::load(path, self.module_bases()?)?);
		}
		Ok(index)
	}

	fn open_reader(&self) -> Result<&TraceIndex> {
		cached(&self.reader, || {
			let mut index = if self.is_ktr() {
				if self.symbol_source.is_some() {
					return Err(invalid("--symbol-source requires an ATR v5 input"));
				}
				let mut file = KtrFile::open(&self.path)?;
				if let Some(i) = self.main_image(&file.header.module_name) {
					file.main_so = Some(self.images()?[i].clone());
				}
				TraceIndex::new(file)
			} else {
				let mut index = TraceIndex::open_atr(&self.path).map_err(|e| {
					let msg = e.to_string();
					if msg.contains("Legacy ATR") {
						let code = if msg.contains("does not match") { "SOURCE_MISMATCH" } else { "SOURCE_REQUIRED" };
						error(code, msg)
					} else if self.path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("atr")) {
						error("CORRUPT_INPUT", msg)
					} else {
						error("UNSUPPORTED_FORMAT", msg)
					}
				})?;
				if let Some(source) = &self.symbol_source {
					if index.archive_version() != Some(5) {
						return Err(invalid("--symbol-source requires an ATR v5 input"));
					}
					index.bind_symbol_source(KtrFile::open(source)?)
						.map_err(|e| error("SOURCE_MISMATCH", e).details(json!({"path":source})))?;
				}
				if let Some(ktr) = index.ktr() {
					let _ = self.origin.set(Stamp::read(&ktr.path)?);
				}
				index
			};
			for (path, image) in self.so.iter().zip(self.images()?) {
				let name = module_name(path);
				if name != basename(&index.session_info().module_name)
					&& let Some(table) = &image.functions
					&& (index.embedded_symbols().is_some_and(|s| s.get(&name).is_some())
						|| index.map_regions().iter().any(|m| basename(&m.path) == name)) {
					index.attach_module_symbols(table.clone())
						.map_err(|e| error("SOURCE_MISMATCH", e).details(json!({"path":path})))?;
				}
			}
			Ok(index)
		})
	}

	pub fn ktr(&self) -> Result<&KtrFile> {
		if self.is_ktr()
			&& let Some(file) = self.reader()?.ktr() {
			return Ok(file);
		}
		Err(error("CAPABILITY_UNAVAILABLE", "Original KTR required").details(json!({"required":"ktr_raw"})))
	}

	pub fn index(&self) -> Result<&TraceIndex> {
		if let Some((_, index)) = self.cached_atr.get() {
			return Ok(index);
		}
		let index = self.reader()?;
		if !self.built.get() {
			if self.reuse.get() == "pending" && self.try_archive()? {
				self.built.set(true);
				return Ok(&self.cached_atr.get().unwrap().1);
			}
			self.prepare(index)?;
			if !self.is_ktr() && let Some(i) = self.main_image(&index.session_info().module_name) {
				index.attach_so_image(&self.so[i])?;
			}
			self.built.set(true);
		}
		Ok(index)
	}

	pub fn resolve(&self, va: u64) -> Result<ResolvedAddr> {
		let reader = self.reader()?;
		let mut location = if let Some(ktr) = reader.ktr() {
			ktr.resolve_va(va)
		} else {
			let info = reader.session_info();
			let maps = reader.map_regions();
			let end = maps.partition_point(|map| map.start <= va);
			let (module, module_offset, is_external) = if info.ranges.iter().any(|r| r.start <= va && va < r.end)
				|| (info.ranges.is_empty() && va >= info.module_base) {
				(info.module_name.clone(), va.saturating_sub(info.module_base), false)
			} else if let Some(map) = maps[..end].last().filter(|map| va < map.end) {
				let path = map.path.trim_end_matches(" (deleted)");
				(
					module_name(Path::new(path)),
					self.module_bases()?.get(path).and_then(|b| va.checked_sub(*b))
						.unwrap_or_else(|| (va - map.start).saturating_add(map.file_offset)),
					true,
				)
			} else {
				(String::new(), 0, true)
			};
			ResolvedAddr { va, module, module_offset, symbol: None, symbol_offset: 0, is_external }
		};
		let name = basename(&location.module);
		if location.symbol.is_none()
			&& let Some(table) = reader.supplemental_symbols().get(name).or_else(|| {
				let store = reader.embedded_symbols()?;
				store.get(&location.module).or_else(|| store.get(name))
			})
			&& let Some(hit) = table.lookup(location.module_offset) {
			location.symbol = Some(hit.name.to_owned());
			location.symbol_offset = hit.in_sym_offset;
		}
		for (image, path) in self.symbol_images()? {
			if path.map_or_else(|| basename(&reader.session_info().module_name) != name, |p| module_name(p) != name) {
				continue;
			}
			if let Some((name, offset)) = image.lookup_plt(location.module_offset).map(|s| (s, 0))
				.or_else(|| image.lookup_func(location.module_offset)) {
				location.symbol = Some(name.to_owned());
				location.symbol_offset = offset;
				break;
			}
		}
		if let Some(alias) = reader.location_alias(&location.module, location.module_offset, va) {
			location.symbol = Some(alias);
			location.symbol_offset = 0;
		}
		Ok(location)
	}
}

pub(super) fn module_name(path: &Path) -> String {
	path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

pub(super) fn basename(path: &str) -> &str {
	path.trim_end_matches(" (deleted)").rsplit(['/', '\\']).next().unwrap_or(path)
}
