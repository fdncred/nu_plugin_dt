pub mod commands;
mod context;
mod datetime;
mod extract;
mod flags;
mod format;
mod input;
mod locale;
mod parallel;
pub mod recurrence;
mod round;
mod span;
mod tag;
mod tag_input;
mod timezone;

use commands::*;
use nu_plugin::{Plugin, PluginCommand};

pub struct DtPlugin;

impl Plugin for DtPlugin {
    fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").into()
    }

    fn commands(&self) -> Vec<Box<dyn PluginCommand<Plugin = Self>>> {
        vec![
            // Base command
            Box::new(Dt),
            // Group commands that list their members
            Box::new(DtGroup::DURATION),
            Box::new(DtGroup::TZ),
            Box::new(DtGroup::TAG),
            // Datetime commands
            Box::new(DtNow),
            Box::new(DtUtcNow),
            Box::new(DtFormat),
            Box::new(DtTo),
            Box::new(DtIn),
            Box::new(DtRelative),
            Box::new(DtRound),
            Box::new(DtSeq),
            Box::new(DtAdd),
            Box::new(DtCompare),
            Box::new(DtParse),
            Box::new(DtPart),
            Box::new(DtSort),
            Box::new(DtSnap),
            Box::new(DtStartOf),
            Box::new(DtEndOf),
            // Duration commands
            Box::new(DtDiff),
            Box::new(DtDurationBalance),
            Box::new(DtDurationFormat),
            Box::new(DtDurationIso8601),
            Box::new(DtDurationRound),
            Box::new(DtSince),
            Box::new(DtUntil),
            // Tag commands
            Box::new(DtTagExec),
            Box::new(DtTagFiles),
            Box::new(DtTagLines),
            Box::new(DtTagStat),
            Box::new(DtUntag),
            // Timezone commands
            Box::new(DtTzCompatible),
            Box::new(DtTzList),
            Box::new(DtTzNext),
            Box::new(DtTzPrev),
            Box::new(DtTzSeq),
        ]
    }
}
