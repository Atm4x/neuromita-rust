mod features {
    mod first { use super::second::Thing; pub struct Thing; }
    mod second { use crate::desktop::features::first::Thing; pub struct Thing; }
}
