use lynx_core::agents::role_profile::{self, RoleProfile};
use lynx_server::rpc::Operation;

use super::{WorktreeTarget, rpc};
use crate::error::AppError;

impl WorktreeTarget {
    pub(crate) fn role_profiles(&self) -> Result<Vec<String>, AppError> {
        match self {
            Self::Local(root) => role_profile::list(root).map_err(role_error),
            Self::Remote(_, entry, endpoint) => rpc(endpoint, entry, Operation::RoleProfiles),
        }
    }

    pub(crate) fn role_profile(&self, id: String) -> Result<RoleProfile, AppError> {
        match self {
            Self::Local(root) => role_profile::read(root, &id).map_err(role_error),
            Self::Remote(_, entry, endpoint) => {
                rpc(endpoint, entry, Operation::ReadRoleProfile { id })
            }
        }
    }

    pub(crate) fn save_role_profile(
        &self,
        id: String,
        instructions: String,
        expected: Option<String>,
    ) -> Result<RoleProfile, AppError> {
        match self {
            Self::Local(root) => {
                role_profile::save(root, &id, instructions, expected.as_deref()).map_err(role_error)
            }
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::SaveRoleProfile {
                    id,
                    instructions,
                    expected,
                },
            ),
        }
    }
}

fn role_error(error: std::io::Error) -> AppError {
    AppError::TaskFailed(error.to_string())
}
