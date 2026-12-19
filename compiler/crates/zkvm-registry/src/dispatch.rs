//! Placeholder for F-19b; filled in the next slice.

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CacheKey {
    pub image_id: String,
    pub backend_id: String,
    pub namespace: String,
}
