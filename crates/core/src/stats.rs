//! Totals for the Day, Week and Stats screens and the sidebar (SPEC.md 4.4–4.8).
//!
//! Every number is the time entries spend inside the period, with entries
//! that cross a day boundary split between the days, and the running entry
//! counted up to now. Deleted entries don't count; archived projects do.

use std::collections::HashMap;

use jiff::Timestamp;
use jiff::civil::Date;
use rusqlite::types::{FromSql, ValueRef};
use rusqlite::{Connection, Row, params};

use crate::calendar::{Calendar, Period};
use crate::db::Now;
use crate::{Db, ProjectId, Result, TaskId};

/// Everything the Stats screen shows for one period (SPEC.md 4.8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stats {
    pub period: Period,
    pub total_secs: i64,
    /// Total divided by the days of the period up to today: days without
    /// time count, days still ahead don't.
    pub daily_average_secs: i64,
    /// Most time first.
    pub by_project: Vec<(ProjectId, i64)>,
    /// Top tasks: most time first. Time without a task isn't listed.
    pub by_task: Vec<(TaskId, i64)>,
    /// One per day of the period, in order.
    pub days: Vec<DayTotals>,
}

/// One day's bar: its total, split by project (most time first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayTotals {
    pub date: Date,
    pub total_secs: i64,
    pub by_project: Vec<(ProjectId, i64)>,
}

impl Db {
    /// Totals for a period, optionally narrowed to one project.
    pub fn stats(
        &self,
        cal: &Calendar,
        period: &Period,
        project: Option<ProjectId>,
    ) -> Result<Stats> {
        let grid = cal.grid(period);
        let spans = self.read(|c, now| Spans::load(c, now, grid.start(), grid.end(), project))?;

        let mut total = 0;
        let mut by_project = vec![0i64; spans.projects.ids.len()];
        let mut by_task = vec![0i64; spans.tasks.ids.len()];
        let mut days: Vec<DayTotals> = (0..grid.days())
            .map(|i| DayTotals {
                date: grid.date(i),
                total_secs: 0,
                by_project: Vec::new(),
            })
            .collect();
        for s in &spans.rows {
            let project = spans.projects.ids[s.project as usize];
            grid.split(s.start, s.end, |i, secs| {
                total += secs;
                by_project[s.project as usize] += secs;
                if s.task != NO_TASK {
                    by_task[s.task as usize] += secs;
                }
                let day = &mut days[i];
                day.total_secs += secs;
                match day.by_project.iter_mut().find(|(p, _)| *p == project) {
                    Some((_, t)) => *t += secs,
                    None => day.by_project.push((project, secs)),
                }
            });
        }
        for day in &mut days {
            sort_desc(&mut day.by_project);
        }
        let elapsed = period.elapsed_days(cal.today(self.now())) as i64;
        Ok(Stats {
            period: *period,
            total_secs: total,
            daily_average_secs: if elapsed > 0 { total / elapsed } else { 0 },
            by_project: sorted(spans.projects.ids.iter().copied().zip(by_project)),
            by_task: sorted(spans.tasks.ids.iter().copied().zip(by_task)),
            days,
        })
    }

    /// One total per day, for the year heatmap (SPEC.md 4.8). Cheaper than
    /// [`Db::stats`] when only the day totals are needed.
    pub fn daily_totals(
        &self,
        cal: &Calendar,
        period: &Period,
        project: Option<ProjectId>,
    ) -> Result<Vec<(Date, i64)>> {
        let grid = cal.grid(period);
        let spans = self.read(|c, now| Spans::load(c, now, grid.start(), grid.end(), project))?;
        let mut totals = vec![0i64; grid.days()];
        for s in &spans.rows {
            grid.split(s.start, s.end, |i, secs| totals[i] += secs);
        }
        Ok(totals
            .into_iter()
            .enumerate()
            .map(|(i, t)| (grid.date(i), t))
            .collect())
    }

    /// A project's time within `[from, to)`, or all of it with `None`: the
    /// project header's "12h week · 140h all" (SPEC.md 4.7).
    pub fn project_total(
        &self,
        project: ProjectId,
        range: Option<(Timestamp, Timestamp)>,
    ) -> Result<i64> {
        self.read(|c, now| match range {
            None => Ok(c
                .prepare_cached(
                    "SELECT COALESCE(SUM(COALESCE(ended_at, MAX(started_at, ?2))) - SUM(started_at), 0)
                     FROM entries WHERE project_id = ?1 AND deleted_at IS NULL",
                )?
                .query_row(params![project, now.secs], |r| r.get(0))?),
            Some((from, to)) => {
                let (from, to) = (from.as_second(), to.as_second());
                let spans = Spans::load(c, now, from, to, Some(project))?;
                Ok(spans.rows.iter().map(|s| (s.end.min(to) - s.start.max(from)).max(0)).sum())
            }
        })
    }
}

const NO_TASK: u32 = u32::MAX;

/// One entry's time, with a running entry ending now. Project and task are
/// indexes into [`Spans`]' interned IDs.
struct Span {
    project: u32,
    task: u32,
    start: i64,
    end: i64,
}

/// The entries that share time with a range, as spans; the caller clips.
///
/// IDs are numbered as they're first seen, keyed by their stored text, so
/// the stats loops add into plain vectors and each distinct UUID is parsed
/// once instead of on every row (with ten years of entries, parsing alone
/// was a fifth of a whole-history Stats range).
struct Spans {
    rows: Vec<Span>,
    projects: Interner<ProjectId>,
    tasks: Interner<TaskId>,
}

impl Spans {
    fn load(
        c: &Connection,
        now: Now,
        from: i64,
        to: i64,
        project: Option<ProjectId>,
    ) -> Result<Spans> {
        let mut spans = Spans {
            rows: Vec::new(),
            projects: Interner::new(),
            tasks: Interner::new(),
        };
        if to <= from {
            return Ok(spans);
        }
        // Entries never overlap, so only the last one starting before `from`
        // can reach into the range.
        let mut stmt = c.prepare_cached(
            "SELECT started_at, COALESCE(ended_at, ?2), project_id, task_id FROM entries
             WHERE deleted_at IS NULL AND started_at < ?1 ORDER BY started_at DESC LIMIT 1",
        )?;
        let mut rows = stmt.query(params![from, now.secs])?;
        if let Some(r) = rows.next()? {
            let end: i64 = r.get(1)?;
            let p: ProjectId = r.get(2)?;
            if end > from && project.is_none_or(|want| want == p) {
                spans.push(r)?;
            }
        }
        drop(rows);
        match project {
            None => {
                let mut stmt = c.prepare_cached(
                    "SELECT started_at, COALESCE(ended_at, ?3), project_id, task_id FROM entries
                     WHERE deleted_at IS NULL AND started_at >= ?1 AND started_at < ?2",
                )?;
                let mut rows = stmt.query(params![from, to, now.secs])?;
                while let Some(r) = rows.next()? {
                    spans.push(r)?;
                }
            }
            Some(p) => {
                let mut stmt = c.prepare_cached(
                    "SELECT started_at, COALESCE(ended_at, ?3), project_id, task_id FROM entries
                     WHERE project_id = ?4 AND deleted_at IS NULL AND started_at >= ?1 AND started_at < ?2",
                )?;
                let mut rows = stmt.query(params![from, to, now.secs, p])?;
                while let Some(r) = rows.next()? {
                    spans.push(r)?;
                }
            }
        }
        Ok(spans)
    }

    /// Adds a row of `started_at, end, project_id, task_id`.
    fn push(&mut self, r: &Row<'_>) -> rusqlite::Result<()> {
        let project = self.projects.intern(r.get_ref(2)?)?;
        let task = match r.get_ref(3)? {
            ValueRef::Null => NO_TASK,
            v => self.tasks.intern(v)?,
        };
        self.rows.push(Span {
            project,
            task,
            start: r.get(0)?,
            end: r.get(1)?,
        });
        Ok(())
    }
}

/// Numbers IDs in the order they're first seen, keyed by their stored text.
struct Interner<T> {
    numbers: HashMap<Box<[u8]>, u32>,
    /// The parsed IDs, by number.
    ids: Vec<T>,
}

impl<T: FromSql> Interner<T> {
    fn new() -> Self {
        Interner {
            numbers: HashMap::new(),
            ids: Vec::new(),
        }
    }

    fn intern(&mut self, v: ValueRef<'_>) -> rusqlite::Result<u32> {
        let text = v.as_bytes()?;
        if let Some(&n) = self.numbers.get(text) {
            return Ok(n);
        }
        let n = self.ids.len() as u32;
        self.ids.push(T::column_result(v)?);
        self.numbers.insert(text.into(), n);
        Ok(n)
    }
}

/// Drops zeros; most time first, ties by ID so the order is stable.
fn sorted<K: Ord + Copy>(totals: impl Iterator<Item = (K, i64)>) -> Vec<(K, i64)> {
    let mut v: Vec<_> = totals.filter(|&(_, t)| t > 0).collect();
    sort_desc(&mut v);
    v
}

fn sort_desc<K: Ord + Copy>(v: &mut [(K, i64)]) {
    v.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
}
