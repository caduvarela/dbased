//! `SortResult` (docs/PROJECT.md 32.5): the loaded rows are compared off the dispatcher.

use dbased_commands::{Event, RequestId, ResultId, SortKey};

use super::Dispatcher;

impl Dispatcher {
    pub(super) async fn sort_result(
        &mut self,
        request: RequestId,
        result: ResultId,
        sort: Option<SortKey>,
    ) {
        let job = match self.results.sort_job(result, sort) {
            Ok(job) => job,
            Err(error) => return self.fail(request, &error).await,
        };
        self.answer(request, move || {
            job.run(sort)?;
            Ok(Event::ResultSorted {
                request,
                result,
                sort,
            })
        });
    }
}
