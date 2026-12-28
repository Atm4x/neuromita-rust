use super::domain::{BranchId, TimelineError, TimelineRepository};
use crate::identity::CharacterId;
pub use neuromita_timeline::view::{ContextEntry, MitaView};

pub struct TimelineMessageQueries;

impl TimelineMessageQueries {
    /// Projects observer knowledge at a fixed repository position.
    pub fn capture(
        repository: &dyn TimelineRepository,
        branch: BranchId,
        character: CharacterId,
        through: Option<u64>,
    ) -> Result<MitaView, TimelineError> {
        let info = repository.branch(branch)?;
        let head = through.unwrap_or(info.head_sequence);
        if head > info.head_sequence {
            return Err(TimelineError::Invalid(
                "context position exceeds branch head",
            ));
        }
        let known = repository.view(branch, character, Some(head))?;
        Ok(MitaView::from_known(branch, head, character, &known))
    }
}
