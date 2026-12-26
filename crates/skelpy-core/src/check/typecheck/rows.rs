//! The rows that leave the server: what a view shows of each to a window, and what a message sends. A row of a view that
//! shows all of its record is a row of that record. Any other is of a kind of its own, that the view names, with the
//! fields it shows and no other, so a screen that reads one the view keeps does not compile, and shows no empty place.
//!
//! A pure takes such a row where it takes one of the record when all it reads of it is there. So a pure is written once,
//! of the record, and the program and a screen both call it.

use super::{ANY_SOURCE, Checker, Scope, TypeError, rec};
use crate::check::given::Given;
use crate::check::personal::show_owned;
use crate::check::program::Program;
use crate::check::replica::replica_record;
use crate::check::types::{Marks, Named, Ty, TyKind, alike, each, fits, show};
use crate::errors::Span;
use crate::ordered::Ordered;
use crate::syntax::ast::{self, Expr, Param};
use crate::syntax::show::written_name;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

/// A pure read with rows of a view in the places of those of its record: the kind of each parameter it is so given, and
/// what it then gives.
pub(super) struct Stood {
    params: Vec<Option<Ty>>,
    gives: Ty,
}

impl Stood {
    /// Puts the rows in the places of a pure, and gives what it is then to give.
    pub(super) fn put_in(self, params: &[Param], scope: &mut Scope) -> Ty {
        for (param, rows) in params.iter().zip(self.params) {
            if let (Some(rows), Some(kept)) = (rows, scope.get(&param.name).map(|kept| kept.marks.clone())) {
                scope.set(param.name.clone(), Ty { kind: rows.kind, marks: kept });
            }
        }
        self.gives
    }
}

/// Why a pure is given no rows of a view in the places of those of its record.
#[derive(Clone)]
pub(super) struct Refused {
    /// What is wrong in it.
    reason: String,
    /// The field that it reads and the row has not, with the view or the message of the row, when that is what is wrong.
    unshown: Option<Unshown>,
}

/// A field of its record that a row has not.
#[derive(Clone, Debug)]
pub struct Unshown {
    field: String,
    /// The view or the message that the row is of.
    of: String,
}

/// What is known of the pures given rows of views, by the pure and the kinds: what each then gives, or why it does not
/// take them.
pub(super) type Known = HashMap<String, Result<Ty, Refused>>;

// `view Short`, or `message Brief`, as a mistake says it.
fn said(prog: &Program, name: &str) -> String {
    format!("{} {name}", if prog.views.contains(name) { "view" } else { "message" })
}

fn row_name(row: &Ty) -> &str {
    if let TyKind::Rec(of) = &row.kind { &of.name } else { "" }
}

// A kind with the rows of `row` in the places of those of its record.
fn put_rows(t: &Ty, record: &str, row: &Ty) -> Ty {
    match &t.kind {
        TyKind::Rec(of) if of.name == record => Ty { kind: row.kind.clone(), marks: t.marks.clone() },
        _ => t.holding(t.holds().into_iter().map(|of| put_rows(of, record, row))).unwrap_or_else(|| t.clone()),
    }
}

impl<'a> Checker<'a> {
    /// The record that a row of a view or of a message is of, in the use of it that the view says; none of another kind.
    pub(super) fn behind(&self, t: &Ty) -> Option<Ty> {
        let TyKind::Rec(of) = &t.kind else { return None };
        Some(Ty::of(TyKind::Rec(self.behind.get(&of.name)?.clone())))
    }

    /// Finds the record of each view and of each message.
    pub(super) fn find_behind(&mut self) {
        let prog = self.prog;
        let shown =
            prog.views.keys().chain(prog.messages.keys()).filter_map(|name| Some((name, prog.shown_of(name)?.0)));
        let shown = shown.map(|(name, of)| (name.to_string(), self.record_of(of)));
        self.behind = Rc::new(shown.collect());
    }

    /// A row of a flow, as a screen reads it: of the record, when the view shows all of it and nothing else, and else of
    /// the kind that the view names. That has the fields the view shows, and a field it reads from a replica, which may be
    /// missing there, and one that reaches only its owner, which is empty for the others, each as an Option.
    pub(super) fn row_of(&mut self, view: &ast::View) -> Ty {
        let prog = self.prog;
        let of = self.behind[&view.name].clone();
        if self.shows_whole(view) {
            return Ty::of(TyKind::Rec(of));
        }
        if !self.dynamic.contains_key(&view.name) {
            let mut fields = self.shown_as_kept(&view.name);
            for lookup in &view.lookups {
                let rows = replica_record(prog, &lookup.replica).map(|rows| self.record_of(rows));
                let found = rows.and_then(|rows| self.field_type(&rows, &lookup.field));
                let source = prog
                    .shared_of(&lookup.replica)
                    .and_then(|shared| shared.replica_of.clone())
                    .unwrap_or_else(|| ANY_SOURCE.into());
                let copy = Marks { copies: BTreeSet::from([source]), ..Marks::default() };
                let t = match found {
                    Some(found) if matches!(found.kind, TyKind::Opt(_)) => found,
                    Some(found) => Ty::opt(found),
                    None => Ty::any(),
                };
                fields.insert(lookup.name.clone(), t.with_marks([&copy]));
            }
            for owned in &view.owned {
                if let Some(found) = fields.get(&owned.name).cloned()
                    && self.is_emptied(&of.name, &owned.name, &found)
                {
                    fields.insert(owned.name.clone(), Ty::opt(found));
                }
            }
            self.dynamic.insert(view.name.clone(), fields);
        }
        rec(&view.name)
    }

    // Whether a view shows all of its record and nothing else, so its rows are rows of the record.
    fn shows_whole(&self, view: &ast::View) -> bool {
        let record = self.prog.record(&self.behind[&view.name].name).expect("a record");
        view.lookups.is_empty()
            && view.owned.is_empty()
            && record.fields.iter().all(|field| ast::is_named(&view.fields, &field.name))
    }

    /// Whether a row of a kind may be said by a name: that of its kind, of the record it is a row of, or of a view whose
    /// rows are rows of that record.
    pub(super) fn is_named(&self, of: &Named, name: &str) -> bool {
        let behind = |name: &str, of: &str| self.behind.get(name).is_some_and(|record| record.name == of);
        of.name == name
            || behind(&of.name, name)
            || behind(name, &of.name) && self.prog.view(name).is_some_and(|view| self.shows_whole(view))
    }

    // The fields of its record that a view or a message has, each of the kind it is kept as.
    fn shown_as_kept(&mut self, name: &str) -> Ordered<Ty> {
        let (prog, of) = (self.prog, self.behind[name].clone());
        let mut out = Ordered::default();
        for field in prog.fields_of(name) {
            out.insert(field.name.clone(), self.place_of(&of, &field.ty));
        }
        out
    }

    // Whether a field that reaches one person is an Option in the row, as it is empty for the others. A person's value
    // stays as it is: it is sealed for the windows it does not reach, as anywhere.
    fn is_emptied(&self, record: &str, name: &str, kept: &Ty) -> bool {
        let personal = |field: &ast::Field| field.name == name && field.personal.is_some();
        !matches!(kept.kind, TyKind::Any | TyKind::Opt(_))
            && !self.prog.record(record).is_some_and(|record| record.fields.iter().any(personal))
    }

    /// A field that a row of a view or of a message has not, and its record has: a mistake of its own. Whether it is one.
    pub(super) fn not_shown_in(&mut self, of: &Named, name: &str, span: &Span) -> bool {
        let prog = self.prog;
        let Some(record) = self.behind.get(&of.name).and_then(|record| prog.record(&record.name)) else { return false };
        if !record.fields.iter().any(|field| field.name == name) {
            return false;
        }
        self.unshown(span, format!("{name} is not in {}", said(prog, &of.name)), name, &of.name);
        true
    }

    fn unshown(&mut self, span: &Span, message: String, field: &str, of: &str) {
        if self.silent() {
            return;
        }
        let whom =
            if self.prog.views.contains(of) { "sends it to everyone it allows" } else { "carries it to the effect" };
        self.errors.push(TypeError {
            span: span.clone(),
            message,
            help: Some(format!("add {field} to {}, which {whom}", said(self.prog, of))),
            replace: Vec::new(),
            in_: self.at.clone(),
            unshown: Some(Unshown { field: field.into(), of: of.into() }),
        });
    }

    /// A value compared or written whole, in a pure given rows of a view in the places of those of its record: that reads
    /// the fields the rows have not.
    pub(super) fn read_whole(&mut self, t: &Ty, done: &str, span: &Span) {
        fn rows<'t>(t: &'t Ty, standing: &[String]) -> Option<&'t str> {
            match &t.kind {
                TyKind::Rec(of) if standing.contains(&of.name) => Some(&of.name),
                _ => t.holds().into_iter().find_map(|of| rows(of, standing)),
            }
        }
        let prog = self.prog;
        let Some(of) = rows(t, &self.standing).map(str::to_string) else { return };
        let Some(record) = prog.record_behind(&of) else { return };
        let known = self.fields_of(&of);
        let Some(field) = record.fields.iter().find(|field| !known.contains(&field.name)) else { return };
        let message = format!("a {} is {done} whole, and {} is not in {}", record.name, field.name, said(prog, &of));
        self.unshown(span, message, &field.name, &of);
    }

    /// The kind of a place that asks for rows of a record, with the rows of a view that are put in it instead; none when
    /// what is put there is no such row.
    pub(super) fn standing_in(&self, got: &Ty, place: &Ty) -> Option<Ty> {
        fn stand(behind: &HashMap<String, Named>, got: &Ty, place: &Ty) -> Ty {
            match (&got.kind, &place.kind) {
                (TyKind::Rec(row), TyKind::Rec(of))
                    if row.name != of.name
                        && (behind.get(&row.name))
                            .is_some_and(|record| fits(&Ty::of(TyKind::Rec(record.clone())), place)) =>
                {
                    Ty { kind: got.kind.clone(), marks: place.marks.clone() }
                }
                (TyKind::Func(..), _) => place.clone(),
                // A value put where an Option of it is asked for.
                (kind, TyKind::Opt(of)) if !matches!(kind, TyKind::Opt(_)) => {
                    Ty { kind: TyKind::Opt(Box::new(stand(behind, got, of))), marks: place.marks.clone() }
                }
                _ if alike(got, place) => {
                    let all = each(place, got, |place, got| Some(stand(behind, got, place)));
                    all.map_or_else(|| place.clone(), |all| Ty { kind: all.kind, marks: place.marks.clone() })
                }
                _ => place.clone(),
            }
        }
        let stood = stand(&self.behind, got, place);
        (stood.kind != place.kind).then_some(stood)
    }

    /// What a call of a pure gives when rows of views are given to it, `rows`, where it takes those of their record, or a
    /// mistake when it reads what they have not.
    pub(super) fn gives_of(&mut self, pure: &'a ast::Pure, rows: &[Option<Ty>], args: &[&'a Expr], ret: Ty) -> Ty {
        let at = rows.iter().position(Option::is_some).expect("a place that rows are put in");
        let row = rows[at].clone().expect("the kind of the rows");
        match self.given_rows(pure, rows, None) {
            Ok(gives) => gives,
            Err(refused) => {
                self.refuse(&pure.name, refused, &row, &args[at].span);
                ret
            }
        }
    }

    /// What a row of a view is, put where a whole row of its record is asked for.
    pub(super) fn part_of_row(&self, got: &Ty, want: &Ty) -> Option<String> {
        let mut rows = Vec::new();
        self.rows_in(&self.standing_in(got, want)?, &mut rows);
        let of = row_name(rows.first()?);
        let fields: Vec<&str> = self.prog.fields_of(of).map(|field| field.name.as_str()).collect();
        let shown = said(self.prog, of);
        Some(format!("a row of {shown} has {} of {}, and not all of it", fields.join(", "), self.behind[of].name))
    }

    /// What a window keeps, a `local` or a `presence`, is sent to the server, and is no row of a view: that is as the
    /// window last received it, and may have changed.
    pub(super) fn kept_by_window(&mut self, name: &str, t: &Ty, at: &Span) {
        let mut rows = Vec::new();
        self.rows_in(t, &mut rows);
        if let Some(row) = rows.iter().map(row_name).find(|row| self.prog.views.contains(row)) {
            self.err(
                at,
                format!("{name} keeps a row of view {row}, which changes on the server"),
                Some(format!("keep which row it is, {name}: Option[Id] = none, and read the row where a for draws it")),
            );
        }
    }

    /// The kind of the place that a function is put in, `place`, of a pure whose other places are given rows of a view,
    /// `rows`: it is given those rows too, so one written there is read with them. None when it is given no such row.
    pub(super) fn function_of_rows(
        &mut self,
        (value, place): (&'a Expr, &Ty),
        rows: &[Option<Ty>],
        given: Option<&Given>,
        scope: &mut Scope,
    ) -> Option<Ty> {
        let TyKind::Func(takes, result) = &place.kind else { return None };
        let mut all = Vec::new();
        rows.iter().flatten().for_each(|one| self.rows_in(one, &mut all));
        let put = |t: &Ty| all.iter().fold(t.clone(), |t, row| put_rows(&t, &self.behind[row_name(row)].name, row));
        let stood: Vec<Ty> = takes.iter().map(put).collect();
        if stood == *takes {
            return None;
        }
        // Where it gives a row of the record, it may give one that it is given.
        let open = put(result) != **result;
        let mut kind = Ty::func(stood.clone(), if open { Ty::any() } else { (**result).clone() });
        let want = given.map_or_else(|| kind.clone(), |given| given.put(&kind, &Ty::any()));
        self.ask(value, &want);
        let got = self.expr(value, scope);
        if let (true, TyKind::Func(_, result)) = (open, &got.kind) {
            kind = Ty::func(stood, (**result).clone());
        }
        fits(&got, &want).then_some(kind)
    }

    /// Whether a pure that an interface asks for, written of a record, takes the rows of a view and gives them in the
    /// places of those of the record.
    pub(super) fn asked_of_rows(&mut self, pure: &'a ast::Pure, row: &Ty) -> Result<(), Refused> {
        let record = self.behind[row_name(row)].name.clone();
        let mut in_rows = |ty| put_rows(&self.with_kinds(&pure.kinds, |checker| checker.taken(ty)), &record, row);
        let params: Vec<Option<Ty>> = pure.params.iter().map(|param| Some(in_rows(&param.ty))).collect();
        let gives = in_rows(&pure.ret);
        self.given_rows(pure, &params, Some(&gives)).map(|_| ())
    }

    /// The mistake of a pure that does not take the rows of a view, `rows`, in the places of those of its record.
    pub(super) fn refuse(&mut self, name: &str, refused: Refused, rows: &Ty, at: &Span) {
        let (prog, name) = (self.prog, written_name(name));
        if let Some(Unshown { field, of }) = refused.unshown {
            let shown = said(prog, &of);
            let owned = prog.view(&of).and_then(|view| view.owned.iter().find(|one| one.name == field));
            if let Some(owned) = owned {
                // The pure would read an Option where the record has the value.
                let message = format!("{name} reads {field}, which {shown} shows only to {}", show_owned(owned));
                self.unshown(at, message, &field, &of);
                let help =
                    format!("take the rows as the view shows them, of the kind {of}, where {field} is an Option");
                if let Some(error) = self.errors.last_mut().filter(|_| !self.quiet && !self.probing) {
                    error.help = Some(help);
                }
            } else {
                self.unshown(at, format!("{name} reads {field}, which is not in {shown}"), &field, &of);
            }
        } else {
            let mut all = Vec::new();
            self.rows_in(rows, &mut all);
            let of = row_name(&all[0]);
            let record = &self.behind[of].name;
            let message = format!("{name} takes {record}, and is not read with a row of {}", said(prog, of));
            self.err(at, message, Some(format!("with it, {}", refused.reason)));
        }
    }

    /// What a pure gives when rows of views are put in the places of those of its record, `params`, one for each of its
    /// parameters: of the kind the pure says, with the rows it was given in it where it gives those.
    ///
    /// The pure is read again with these kinds, apart from what is known of it, and once for each kinds. `asked` is the
    /// one kind that it may give, when a place says it.
    pub(super) fn given_rows(
        &mut self,
        pure: &'a ast::Pure,
        params: &[Option<Ty>],
        asked: Option<&Ty>,
    ) -> Result<Ty, Refused> {
        let kinds: Vec<String> = params.iter().map(|one| one.as_ref().map(show).unwrap_or_default()).collect();
        let key = format!("{}({}) {}", pure.name, kinds.join(", "), asked.map(show).unwrap_or_default());
        if let Some(known) = self.stood.get(&key) {
            return known.clone();
        }
        let gives = self.with_kinds(&pure.kinds, |checker| checker.taken(&pure.ret));
        // What is wrong in what it calls is said there.
        self.pure_marks(&pure.name);
        let mut rows: Vec<Ty> = Vec::new();
        for param in params.iter().flatten() {
            self.rows_in(param, &mut rows);
        }
        // It gives rows it was given, or some that it was not.
        let mut each: Vec<Ty> = asked.cloned().into_iter().collect();
        let with = rows.iter().map(|row| put_rows(&gives, &self.behind[row_name(row)].name, row));
        for one in with.chain([gives.clone()]).filter(|_| asked.is_none()) {
            if !each.contains(&one) {
                each.push(one);
            }
        }
        let before = self.stood.clone();
        let mut refused = None;
        for gives in each {
            // One that comes back to itself is given the same, and gives the same.
            self.stood.insert(key.clone(), Ok(gives.clone()));
            match self.read_with(pure, &rows, Stood { params: params.to_vec(), gives: gives.clone() }) {
                None => return Ok(gives),
                Some(wrong) => refused = refused.or(Some(wrong)),
            }
            self.stood.clone_from(&before);
        }
        let refused = refused.expect("a reading that found what is wrong");
        self.stood.insert(key, Err(refused.clone()));
        Err(refused)
    }

    // The rows of views and of messages in a kind, each once.
    fn rows_in(&self, t: &Ty, out: &mut Vec<Ty>) {
        if self.behind(t).is_some() && !out.contains(t) {
            out.push(Ty::of(t.kind.clone()));
        }
        t.holds().into_iter().for_each(|of| self.rows_in(of, out));
    }

    // Reads a pure with rows of views in the places of those of its record. The first thing wrong in it.
    fn read_with(&mut self, pure: &'a ast::Pure, rows: &[Ty], stood: Stood) -> Option<Refused> {
        let mut aside = Checker {
            shared: Rc::clone(&self.shared),
            marks: Rc::clone(&self.marks),
            behind: Rc::clone(&self.behind),
            made_from: std::mem::take(&mut self.made_from),
            read_marks: std::mem::take(&mut self.read_marks),
            stood: std::mem::take(&mut self.stood),
            ..Checker::new(self.prog)
        };
        for of in rows.iter().map(row_name) {
            // A field that the row has as another kind than the record is not the one that the pure reads.
            let owned = self.prog.view(of).map(|view| view.owned.as_slice()).unwrap_or_default();
            let mut fields = Ordered::default();
            for (name, kept) in aside.shown_as_kept(of).iter() {
                if !owned.iter().any(|one| one.name == name) || !aside.is_emptied(&self.behind[of].name, name, kept) {
                    fields.insert(name, kept.clone());
                }
            }
            aside.dynamic.insert(of.to_string(), fields);
            aside.standing.push(of.to_string());
        }
        aside.pure(pure, Some(stood));
        self.made_from = std::mem::take(&mut aside.made_from);
        self.read_marks = std::mem::take(&mut aside.read_marks);
        self.stood = std::mem::take(&mut aside.stood);
        let wrong = aside.errors.into_iter().next()?;
        Some(Refused { reason: wrong.message, unshown: wrong.unshown })
    }
}
