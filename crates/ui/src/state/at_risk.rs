/// What quitting, or releasing a connection, would throw away (docs/PROJECT.md 9.1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkAtRisk {
    pub open_transactions: usize,
    pub staged_changes: usize,
    /// The tables with staged changes.
    pub staged_tables: Vec<String>,
}

impl WorkAtRisk {
    pub fn is_empty(&self) -> bool {
        self.open_transactions == 0 && self.staged_changes == 0
    }

    /// One sentence for each kind of loss, empty when there is none.
    pub fn consequence(&self) -> String {
        let staged = (self.staged_changes > 0)
            .then(|| staged_consequence(self.staged_changes, &self.staged_tables));
        let rolled_back =
            (self.open_transactions > 0).then(|| rollback_consequence(self.open_transactions));
        let sentences: Vec<String> = staged.into_iter().chain(rolled_back).collect();
        sentences.join(" ")
    }

    /// The button that quits and loses it.
    pub fn quit_label(&self) -> &'static str {
        match (self.staged_changes > 0, self.open_transactions > 0) {
            (true, true) => "Discard, roll back and quit",
            (true, false) => "Discard and quit",
            _ => "Roll back and quit",
        }
    }
}

/// What every confirmation that releases sessions says about their transactions.
pub fn rollback_consequence(transactions: usize) -> String {
    if transactions == 1 {
        return "The open transaction will be rolled back.".to_string();
    }
    format!("{transactions} open transactions will be rolled back.")
}

/// What every confirmation that drops staged row changes says about them.
pub fn staged_consequence(changes: usize, tables: &[String]) -> String {
    let place = if tables.is_empty() {
        String::new()
    } else {
        format!(" in {}", tables.join(", "))
    };
    if changes == 1 {
        return format!("1 staged change{place} has not been applied and will be lost.");
    }
    format!("{changes} staged changes{place} have not been applied and will be lost.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_risk(open_transactions: usize, staged_changes: usize) -> WorkAtRisk {
        let tables = ["public.users", "public.orders"];
        WorkAtRisk {
            open_transactions,
            staged_changes,
            staged_tables: tables.map(String::from).into(),
        }
    }

    #[test]
    fn each_kind_of_loss_gets_its_sentence_and_the_button_says_both() {
        assert_eq!(
            at_risk(2, 3).consequence(),
            "3 staged changes in public.users, public.orders have not been applied and will be \
             lost. 2 open transactions will be rolled back."
        );
        assert_eq!(at_risk(2, 3).quit_label(), "Discard, roll back and quit");
        assert_eq!(
            at_risk(1, 0).consequence(),
            "The open transaction will be rolled back."
        );
        assert_eq!(at_risk(1, 0).quit_label(), "Roll back and quit");
        assert_eq!(at_risk(0, 1).quit_label(), "Discard and quit");
        assert!(WorkAtRisk::default().is_empty());
        assert_eq!(WorkAtRisk::default().consequence(), "");
    }

    #[test]
    fn without_table_names_the_text_only_counts() {
        assert_eq!(
            staged_consequence(1, &[]),
            "1 staged change has not been applied and will be lost."
        );
    }
}
