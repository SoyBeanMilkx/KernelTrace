use super::*;

#[derive(Serialize)]
pub struct Frame {
	pub first: Location,
	pub name: String,
	pub module: String,
	pub parent: Option<usize>,
	#[serde(skip)]
	pub depth: usize,
	pub steps: u64,
	pub own: u64,
	pub calls: usize,
}

impl TraceIndex {
	pub fn flame(&self, scope: Scope, fold: bool) -> Result<Vec<Frame>> {
		self.frames(scope, fold, false)
	}

	pub fn stack_profile(&self, scope: Scope) -> Result<Vec<Frame>> {
		self.frames(scope, false, true)
	}

	fn frames(&self, scope: Scope, fold: bool, by_thread: bool) -> Result<Vec<Frame>> {
		let mut lookup = FxHashMap::default();
		let mut stack = Vec::<(u16, usize)>::new();
		let mut frames = Vec::<Frame>::new();
		let names = self.names.read().unwrap();
		self.visit_calls(scope, |_, n, own, total| {
			while stack.last().is_some_and(|&(depth, _)| depth >= n.depth) {
				stack.pop();
			}
			if total == 0 && !by_thread {
				return;
			}
			let parent = stack.last().map(|&(_, id)| id);
			if fold
				&& n.is_external
				&& let Some(id) = parent
			{
				frames[id].own += own;
				return;
			}
			let key = (if by_thread { n.tid } else { 0 }, parent, n.target_va);
			let id = *lookup.entry(key).or_insert_with(|| {
				let id = frames.len();
				frames.push(Frame {
					first: n.into(),
					name: names.name(n).into(),
					module: n.module.clone(),
					parent,
					depth: stack.len(),
					steps: 0,
					own: 0,
					calls: 0,
				});
				id
			});
			let f = &mut frames[id];
			f.steps += total;
			f.own += own;
			f.calls += 1;
			stack.push((n.depth, id));
		})?;
		Ok(frames)
	}
}
