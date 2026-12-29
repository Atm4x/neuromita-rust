//! Public data layout and internal storage primitives shared with document retrieval.
pub use neuromita_portable::{PortableDataRoot, PublicationDurability};
pub(crate) use neuromita_portable::{
    create_private_directory, file_publication, redirected, sha256_hex, space,
};
