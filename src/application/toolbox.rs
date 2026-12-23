//! The installed tools, by name.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::ports::{ChatTool, ModelCatalog, PlanMeter, ToolError};
use crate::domain::model::ProviderId;

#[derive(Clone)]
pub struct Tool {
    pub chat: Arc<dyn ChatTool>,
    pub meter: Arc<dyn PlanMeter>,
    pub catalog: Arc<dyn ModelCatalog>,
}

#[derive(Clone, Default)]
pub struct Toolbox(BTreeMap<ProviderId, Tool>);

impl Toolbox {
    #[must_use]
    pub fn with(mut self, provider: ProviderId, tool: Tool) -> Self {
        self.0.insert(provider, tool);
        self
    }

    pub fn get(&self, provider: ProviderId) -> Result<&Tool, ToolError> {
        self.0.get(&provider).ok_or_else(|| ToolError::NotInstalled(provider.display_name().into()))
    }

    pub fn iter(&self) -> impl Iterator<Item = (ProviderId, &Tool)> {
        self.0.iter().map(|(provider, tool)| (*provider, tool))
    }
}
