//! Library operations that need more than a plain library call (visibility, playback state).

use sounder_model::{ClipId, ClipPage, ClipQuery};

use super::{AppCore, CoreResult};

/// Largest page a query may ask for.
pub const MAX_QUERY_LIMIT: u32 = 500;

impl AppCore {
    /// Query clips. Without an explicit visibility the active profile's applies.
    pub fn query_clips(&self, mut query: ClipQuery) -> CoreResult<ClipPage> {
        let vis = query.visibility.take().unwrap_or_else(|| self.visibility());
        query.limit = query.limit.map(|limit| limit.min(MAX_QUERY_LIMIT));
        Ok(self.library.query(&query, &vis)?)
    }

    /// Delete clips (stopping them first).
    pub fn delete_clips(&self, clip_ids: &[ClipId]) -> CoreResult<()> {
        for id in clip_ids {
            self.stop_clip(id);
        }
        Ok(self.library.delete_clips(clip_ids)?)
    }
}
