use super::index::{TRACE_PAGE_SIZE, TraceIndex};
use crate::error::{CortexError, Result};
use crate::model::CallNode;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::io;

pub(super) const DOCUMENT: (u32, u32, u32) = (u32::MAX, u32::MAX, 0);

#[derive(Default, Serialize, Deserialize)]
pub struct Notebook {
	pub revision: u64,
	pub marks: Vec<Mark>,
	pub aliases: Vec<Alias>,
}

#[derive(Serialize, Deserialize)]
pub struct Mark {
	pub tid: u32,
	pub step: u64,
	pub call: u32,
	pub bookmark: bool,
	pub note: String,
}

#[derive(Serialize, Deserialize)]
pub struct Alias {
	pub module: String,
	pub address: String,
	pub relative: bool,
	pub name: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Edit {
	Mark {
		tid: u32,
		step: u64,
		bookmark: bool,
		note: String,
	},
	Rename {
		tid: u32,
		call: u32,
		name: String,
	},
}

#[derive(Default)]
pub(super) struct Names {
	book_revision: u64,
	pub revision: u64,
	session: FxHashMap<u64, String>,
	modules: FxHashMap<String, FxHashMap<(bool, u64), String>>,
}

impl Names {
	pub fn name<'a>(&'a self, node: &'a CallNode) -> &'a str {
		self.alias(node).unwrap_or(&node.name)
	}

	pub fn alias(&self, node: &CallNode) -> Option<&str> {
		self.lookup(&node.module, node.target_offset, node.target_va)
	}

	fn lookup(&self, module: &str, offset: Option<u64>, va: u64) -> Option<&str> {
		self.session.get(&va).or_else(|| {
			let m = self.modules.get(module)?;
			offset.and_then(|n| m.get(&(true, n))).or_else(|| m.get(&(false, va)))
		}).map(String::as_str)
	}

	fn sync(&mut self, book: &Notebook) {
		if self.book_revision == book.revision {
			return;
		}
		self.book_revision = book.revision;
		let mut modules: FxHashMap<String, FxHashMap<(bool, u64), String>> = FxHashMap::default();
		for a in &book.aliases {
			if let Ok(address) = u64::from_str_radix(a.address.trim_start_matches("0x"), 16) {
				modules
					.entry(a.module.clone())
					.or_default()
					.insert((a.relative, address), a.name.clone());
			}
		}
		if self.modules != modules {
			self.modules = modules;
			self.revision = book.revision;
		}
	}
}

fn decode(text: Option<String>) -> io::Result<Notebook> {
	text.map(|s| serde_json::from_str(&s).map_err(io::Error::other))
		.transpose()
		.map(Option::unwrap_or_default)
}
impl TraceIndex {
	pub fn has_session_aliases(&self) -> bool {
		!self.names.read().unwrap().session.is_empty()
	}

	pub fn set_session_aliases(&self, entries: Vec<(u64, String)>) {
		self.names.write().unwrap().session = entries.into_iter().collect();
	}

	pub fn location_alias(&self, module: &str, offset: u64, va: u64) -> Option<String> {
		self.names.read().unwrap().lookup(module, Some(offset), va).map(str::to_owned)
	}

	pub fn notebook(&self) -> Result<Notebook> {
		let mut store = self.flows.lock().unwrap();
		let book = decode(store.document(DOCUMENT)?)?;
		self.names.write().unwrap().sync(&book);
		Ok(book)
	}
	pub fn edit_notebook(&self, revision: u64, edit: Edit) -> Result<Notebook> {
		let data = self.workspace()?;
		let mut store = self.flows.lock().unwrap();
		let book = store
			.update_document(DOCUMENT, |text| {
				let mut book = decode(text)?;
				if revision != book.revision {
					return Err(io::Error::new(
						io::ErrorKind::WouldBlock,
						"Annotations changed. Reopen the editor to load the latest changes.",
					));
				}
				match edit {
					Edit::Mark {
						tid,
						step,
						bookmark,
						note,
					} => {
						if note.len() > 65536 {
							return Err(io::Error::other("Note exceeds 64 KiB"));
						}
						let thread = data
							.threads
							.get(&tid)
							.filter(|t| step < t.count)
							.ok_or_else(|| io::Error::other("Unknown step"))?;
						let block = &thread.blocks[step as usize / TRACE_PAGE_SIZE];
						let call = block
							.read(&data.backing, &data.assembly)
							.map_err(io::Error::other)?[step as usize % TRACE_PAGE_SIZE]
							.call;
						book.marks.retain(|m| m.tid != tid || m.step != step);
						if bookmark || !note.trim().is_empty() {
							book.marks.push(Mark {
								tid,
								step,
								call,
								bookmark,
								note,
							});
						}
						book.marks.sort_unstable_by_key(|m| (m.tid, m.step));
					}
					Edit::Rename { tid, call, name } => {
						let node = data
							.calls
							.node(tid, call)
							.ok_or_else(|| io::Error::other("Unknown function invocation"))?;
						let name = name.trim();
						if name.len() > 256 || name.chars().any(char::is_control) {
							return Err(io::Error::other(
								"Enter a single-line function name of at most 256 bytes",
							));
						}
						let address =
							format!("{:#x}", node.target_offset.unwrap_or(node.target_va));
						let relative = node.target_offset.is_some();
						book.aliases.retain(|a| {
							a.module != node.module
								|| a.address != address || a.relative != relative
						});
						if !name.is_empty() && name != node.name {
							book.aliases.push(Alias {
								module: node.module,
								address,
								relative,
								name: name.into(),
							});
						}
					}
				}
				book.revision = book
					.revision
					.checked_add(1)
					.ok_or_else(|| io::Error::other("Annotation revision overflow"))?;
				Ok((
					serde_json::to_string(&book).map_err(io::Error::other)?,
					book,
				))
			})
			.map_err(CortexError::Io)?;
		self.names.write().unwrap().sync(&book);
		Ok(book)
	}
}
