//! Read-only local views in pure code. Track live loans on each path during
//! compilation. Ordinary values have lexical lifetimes in Engine::block.
use super::compiler::{error, Check, Cursor};
use super::{Expr, Map, Statement, Symbols};
use crate::lexer::Token;

#[derive(Clone, PartialEq, Eq)]
struct Reader {
    owner: String,
    block: usize,
}

#[derive(Default, Clone, PartialEq, Eq)]
pub(super) struct Loans(Map<Reader>);

impl Loans {
    pub(super) fn borrow(
        &mut self, cursor: &mut Cursor<'_>, vars: &mut Symbols, block: usize,
    ) -> Check<Statement> {
        let target = cursor.cur();
        let owner = cursor.name()?;
        if self.0.contains_key(&owner) {
            return Err(error(target, "ST184", "borrow from the owner, not from a read view"));
        }
        let ty = vars.get(&owner).cloned()
            .ok_or_else(|| error(target, "ST110", "expected an initialised local or parameter"))?;
        cursor.expect("as")?;
        let at = cursor.cur();
        let view = cursor.name()?;
        if vars.contains_key(&view) {
            return Err(error(at, "ST110", "a read view needs a fresh binding"));
        }
        self.0.insert(view.clone(), Reader { owner: owner.clone(), block });
        vars.insert(view.clone(), ty);
        Ok(Statement::Bind(view, Expr::Local(owner)))
    }

    pub(super) fn release(&mut self, cursor: &mut Cursor<'_>, vars: &mut Symbols) -> Check<Statement> {
        let at = cursor.cur();
        let view = cursor.name()?;
        if self.0.remove(&view).is_none() {
            return Err(error(at, "ST186", "release requires a live read view"));
        }
        vars.remove(&view);
        Ok(Statement::Release(view))
    }

    pub(super) fn check_update(&self, at: Token<'_>, name: &str) -> Check<()> {
        if self.0.contains_key(name) {
            return Err(error(at, "ST184", "a borrowed view is read-only"));
        }
        if let Some((view, _)) = self.0.iter().find(|(_, loan)| loan.owner == name) {
            return Err(error(at, "ST184", format!("release {view} before changing {name}")));
        }
        Ok(())
    }

    // A function return exits every active scope. A block's closing brace
    // must settle only the loans introduced in that particular block.
    pub(super) fn check_exit(&self, at: Token<'_>, block: Option<usize>) -> Check<()> {
        if let Some((view, loan)) = self.0.iter().find(|(_, l)| block.is_none_or(|b| l.block == b)) {
            return Err(error(at, "ST183",
                format!("release {view} before leaving this scope (borrowed from {})", loan.owner)));
        }
        Ok(())
    }

    // A branch ending in return cannot influence the next statement.
    pub(super) fn join(
        at: Token<'_>, joined: &mut Option<Self>, path: Self, returns: bool,
    ) -> Check<()> {
        if returns { return Ok(()); }
        if let Some(other) = joined {
            if *other != path {
                return Err(error(at, "ST185", "continuing branches must release the same read views"));
            }
        } else {
            *joined = Some(path);
        }
        Ok(())
    }

    pub(super) fn resume(&mut self, joined: Option<Self>, vars: &mut Symbols) {
        let next = joined.unwrap_or_default();
        for view in self.0.keys() {
            if !next.0.contains_key(view) { vars.remove(view); }
        }
        *self = next;
    }
}
