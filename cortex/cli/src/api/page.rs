use super::*;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};

pub(super) struct Page {
	pub data: Value,
	pub scope: Value,
	pub total: Option<u64>,
	pub scanned: Option<u64>,
	pub warnings: Vec<Value>,
	pub rows: Vec<u8>,
	pub next: Option<Value>,
	pub reason: &'static str,
	checkpoints: Vec<Checkpoint>,
	bounds: Option<(Value, Value)>,
}

struct Checkpoint {
	end: usize,
	next: Value,
	scanned: Option<u64>,
	state: PageState,
}

enum PageState {
	Fixed,
	Data(Value),
	Memory(Vec<Value>),
}

fn cursor(q: &Query, source: &str, pos: &Value) -> Result<String> {
	let raw = serde_json::to_vec(&(1, source, &q.key, pos))?;
	Ok(format!("{}.{}", URL_SAFE_NO_PAD.encode(&raw), context::digest(&raw)))
}

impl Query {
	pub fn restore(&mut self, source: &str) -> Result<()> {
		let Some(token) = self.s("cursor") else { return Ok(()) };
		let bad = || error("INVALID_CURSOR", "Cursor does not match this query");
		let (encoded, check) = token.split_once('.').ok_or_else(bad)?;
		let raw = URL_SAFE_NO_PAD.decode(encoded).map_err(|_| bad())?;
		if context::digest(&raw) != check {
			return Err(bad());
		}
		let (version, origin, key, pos): (u32, String, String, Value) =
			serde_json::from_slice(&raw).map_err(|_| bad())?;
		if key != self.key || pos.is_null() {
			return Err(bad());
		}
		if origin != source || version != 1 {
			return Err(error("STALE_CURSOR", "Source or index rules have changed"));
		}
		self.pos = pos;
		Ok(())
	}

	pub fn preflight(&self, ctx: &Context, page: &Page) -> Result<()> {
		self.check()?;
		ctx.check()?;
		let required = page.encode(self, Some(ctx))?.len();
		if required > self.max_bytes {
			return Err(too_large(required));
		}
		Ok(())
	}

	fn project(&self, row: &mut Value) {
		if let Some(obj) = row.as_object_mut()
			&& self.args.get("fields").is_some() {
			obj.retain(|key, _| matches!(key.as_str(), "unavailable" | "validity_map" | "group_id") || self.wants(key) || spec::in_set(self.shape.keys, key));
		}
		if self.args.get("text_offset").is_none() && self.args.get("text_length").is_none() {
			return;
		}
		let key = self.text_field();
		if let Some(s) = row[key].as_str() {
			let offset = self.u("text_offset").unwrap_or(0);
			let start = offset.min(s.len() as u64) as usize;
			let end = (start + self.n("text_length").unwrap_or(4096) as usize).min(s.len());
			row[key] = json!({
				"offset":offset.to_string(), "total_bytes":s.len().to_string(),
				"bytes_base64":STANDARD.encode(&s.as_bytes()[start..end]),
				"next_offset":(end < s.len()).then(||end.to_string())
			});
		}
	}
}

fn too_large(bytes: usize) -> Error {
	error("RESPONSE_TOO_LARGE", "Increase --max-bytes for the response envelope")
		.details(json!({"required_bytes":bytes.to_string(),"component":"envelope"}))
}

impl Page {
	pub fn new(data: Value) -> Self {
		Self {
			data,
			scope: json!({}),
			total: None,
			scanned: None,
			warnings: Vec::new(),
			rows: Vec::new(),
			next: None,
			reason: "page_size",
			checkpoints: Vec::new(),
			bounds: None,
		}
	}

	pub fn push(&mut self, q: &Query, mut row: Value, next: Value) -> bool {
		q.project(&mut row);
		self.write_row(q, &row, next)
	}

	pub fn write_row(&mut self, q: &Query, row: &impl serde::Serialize, next: Value) -> bool {
		let start = q.metrics.then(std::time::Instant::now);
		if q.output() == "summary" {
			let mut key = serde_json::to_value(row).expect("Serializable row");
			if let Some(fields) = key.as_object_mut() {
				fields.retain(|k, _| spec::in_set(q.shape.keys, k));
			}
			if let Some((_, last)) = &mut self.bounds {
				*last = key;
			} else {
				self.bounds = Some((key.clone(), key));
			}
		} else {
			if !self.rows.is_empty() {
				self.rows.push(b',');
			}
			serde_json::to_writer(&mut self.rows, row).expect("Serializable row");
		}
		if let Some(start) = start {
			q.row_time.set(q.row_time.get() + start.elapsed());
		}
		self.checkpoints.push(Checkpoint {
			end: self.rows.len(),
			next,
			scanned: self.scanned,
			state: match q.cmd.as_str() {
				_ if q.output() == "summary" => PageState::Fixed,
				"search" | "taint" | "references" => PageState::Data(self.data.clone()),
				"memory" => PageState::Memory(self.warnings.clone()),
				_ => PageState::Fixed,
			},
		});
		let full = self.rows.len() >= q.max_bytes;
		if full || self.checkpoints.len() >= q.limit {
			self.next = Some(self.checkpoints.last().unwrap().next.clone());
			if full {
				self.reason = "byte_budget";
			}
			return false;
		}
		true
	}

	pub fn list(&mut self, q: &Query, count: usize, mut make: impl FnMut(usize) -> Result<Value>) -> Result<()> {
		self.total = Some(count as u64);
		let start = q.pos.as_u64().unwrap_or(0) as usize;
		if start > count {
			return Err(error("INVALID_CURSOR", "Cursor outside list"));
		}
		for i in start..count {
			q.check()?;
			if !self.push(q, make(i)?, json!(i + 1)) {
				if i + 1 == count {
					self.next = None;
				}
				break;
			}
		}
		Ok(())
	}

	fn encode(&self, q: &Query, ctx: Option<&Context>) -> Result<Vec<u8>> {
		let token = self
			.next
			.as_ref()
			.map(|pos| cursor(q, &ctx.map(|c| c.signature(q)).unwrap_or_default(), pos))
			.transpose()?;
		let mut scope = q.scope.clone();
		if let Some(extra) = self.scope.as_object() {
			scope.as_object_mut().unwrap().extend(extra.clone());
		}
		let total = if q.shape.list() { self.total } else { Some(0) };
		let meta = json!({
			"returned":self.checkpoints.len(), "total":total.map(|v|v.to_string()), "scanned":self.scanned.map(|v|v.to_string()),
			"complete":token.is_none(), "has_more":token.is_some(), "next_cursor":token,
			"stop_reason":if self.next.is_some() {self.reason} else {"end"}
		});
		let mut response = json!({
			"schema_version":1,"command":q.cmd,"id":q.id,"ok":true,
			"data":self.data,"page":meta,"warnings":self.warnings
		});
		if q.output() == "full" {
			response["scope"] = scope;
			response["source"] = json!(ctx.map(Context::source));
			response["error"] = Value::Null;
		} else {
			response["output"] = json!(q.output());
			response["view"] = json!(q.s(spec::selector(&q.cmd)));
			if q.output() == "summary" {
				response["summary"] = json!({
					"count":self.checkpoints.len(),
					"first":self.bounds.as_ref().map(|v| &v.0),
					"last":self.bounds.as_ref().map(|v| &v.1)
				});
			}
		}
		let mut buf = serde_json::to_vec(&response)?;
		buf.pop();
		buf.extend_from_slice(b",\"items\":[");
		buf.extend_from_slice(&self.rows);
		buf.extend_from_slice(b"]}\n");
		Ok(buf)
	}

	pub fn fits_first(&mut self, q: &Query, ctx: &Context, mut row: Value, next: Option<Value>) -> Result<bool> {
		q.project(&mut row);
		self.next = next;
		let reason = std::mem::replace(&mut self.reason, "byte_budget");
		let size = self.encode(q, Some(ctx))?.len() + serde_json::to_vec(&row)?.len();
		self.next = None;
		self.reason = reason;
		Ok(size <= q.max_bytes)
	}

	pub fn finish(mut self, q: &Query, ctx: Option<&Context>) -> Result<(Vec<u8>, Option<Value>)> {
		loop {
			let buf = self.encode(q, ctx)?;
			if buf.len() <= q.max_bytes {
				return Ok((buf, self.next));
			}
			if self.rows.is_empty() {
				return Err(too_large(buf.len()));
			}
			if self.checkpoints.len() == 1 {
				if q.cmd == "decode"
					&& q.view("") == "steps"
					&& q.args.get("max_bytes").is_none()
					&& (q.s("detail") == Some("full") || q.args.get("fields").is_some())
					&& q.wants("mem")
					&& buf.len() <= spec::MAX_RESPONSE_BYTES as usize {
					return Ok((buf, self.next));
				}
				let mut key: Value = serde_json::from_slice(&self.rows)?;
				self.rows.clear();
				self.checkpoints.clear();
				if let Some(fields) = key.as_object_mut() {
					fields.retain(|k, _| spec::in_set(q.shape.keys, k));
				}
				let envelope = self.encode(q, ctx)?.len();
				if envelope > q.max_bytes {
					return Err(too_large(envelope));
				}
				return Err(error("ITEM_TOO_LARGE", "Increase --max-bytes, reduce fields or use smaller chunks")
					.details(json!({"required_bytes":buf.len().to_string(),"key":key})));
			}
			let room = q.max_bytes.saturating_sub(buf.len() - self.rows.len());
			let count = self.checkpoints.partition_point(|item| item.end <= room).max(1);
			self.checkpoints.truncate(count);
			let last = self.checkpoints.last().unwrap();
			self.rows.truncate(last.end);
			self.next = Some(last.next.clone());
			self.reason = "byte_budget";
			self.scanned = last.scanned;
			match &last.state {
				PageState::Data(data) => self.data.clone_from(data),
				PageState::Memory(warnings) => self.warnings.clone_from(warnings),
				PageState::Fixed => {}
			}
		}
	}
}
