//! How wide the two columns at the left of the thread are: the tasks, then the open task.

/// A column the human can make wider or narrower.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The list of the tasks.
    Tasks,
    /// The sections of the open task: agents, git, files.
    Task,
}

/// Narrower, the titles say nothing: folding the column is better.
const NARROWEST: f32 = 220.;
const WIDEST: f32 = 640.;
/// What stays for the page of the task: its title bar needs it for its buttons.
const PAGE: f32 = 620.;

impl Side {
    /// The width before the human changes it, in logical pixels.
    pub fn usual(self) -> f32 {
        match self {
            Self::Tasks => 290.,
            Self::Task => 300.,
        }
    }

    /// The closest width a column may have.
    pub fn allowed(width: f32) -> f32 {
        width.clamp(NARROWEST, WIDEST)
    }
}

/// The widths on screen of the tasks and of the open task, from the ones the human chose: the
/// conversation keeps some room in a small window. A folded column comes with its own width and
/// `false`: it does not shrink.
pub fn fit(window: f32, tasks: (f32, bool), task: (f32, bool)) -> (f32, f32) {
    let mut over = (tasks.0 + task.0 + PAGE - window).max(0.);
    let mut shrink = |(width, may): (f32, bool)| {
        let less = if may {
            over.min((width - NARROWEST).max(0.))
        } else {
            0.
        };
        over -= less;
        width - less
    };
    let task = shrink(task);
    (shrink(tasks), task)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_stays_readable() {
        assert_eq!(Side::allowed(10.), NARROWEST);
        assert_eq!(Side::allowed(333.), 333.);
        assert_eq!(Side::allowed(5000.), WIDEST);
    }

    #[test]
    fn the_conversation_keeps_its_room() {
        let (tasks, task) = ((400., true), (500., true));
        assert_eq!(fit(2000., tasks, task), (400., 500.));
        assert_eq!(fit(1420., tasks, task), (400., 400.));
        assert_eq!(fit(1100., tasks, task), (260., 220.));
        // Too small for everything: never under the narrowest.
        assert_eq!(fit(700., tasks, task), (220., 220.));
        assert_eq!(fit(1100., (57., false), task), (57., 423.));
    }
}
