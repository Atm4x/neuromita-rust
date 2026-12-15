use neuromita::presentation::GuiPresenter;

fn current(api: &GuiPresenter) { let _ = &api.memory; }

#[cfg(test)]
mod tests {
    use neuromita::{api::MemoryTransferApi, settings::SettingsApi};
}
