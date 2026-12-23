//! Synchronous component bindings for the same host state used by core modules.
use super::{HostState, StorageError, storage as app_storage};

wasmtime::component::bindgen!({
    path: "../../wit",
    world: "guest",
    imports: { default: trappable },
});

use omnirt::app::{clock, data_points, logging, storage};

impl logging::Host for HostState {
    fn log(&mut self, message: String) -> wasmtime::Result<()> {
        self.log_line(&message)
    }
}

impl storage::Host for HostState {
    fn get(&mut self, key: Vec<u8>) -> wasmtime::Result<Option<Vec<u8>>> {
        Ok(app_storage(self, "omnirt.storage_get")?.get(&key))
    }

    fn set(
        &mut self,
        key: Vec<u8>,
        value: Vec<u8>,
    ) -> wasmtime::Result<Result<(), storage::StorageError>> {
        Ok(app_storage(self, "omnirt.storage_set")?
            .set(&key, &value)
            .map_err(storage_error))
    }

    fn delete(&mut self, key: Vec<u8>) -> wasmtime::Result<Result<bool, storage::StorageError>> {
        Ok(app_storage(self, "omnirt.storage_delete")?
            .delete(&key)
            .map_err(storage_error))
    }
}

fn storage_error(error: StorageError) -> storage::StorageError {
    match error {
        StorageError::InvalidKey => storage::StorageError::InvalidKey,
        StorageError::QuotaExceeded => storage::StorageError::QuotaExceeded,
    }
}

impl clock::Host for HostState {
    fn now(&mut self) -> wasmtime::Result<u64> {
        self.read_clock()
    }
}

impl data_points::Host for HostState {
    fn get(&mut self, name: String) -> wasmtime::Result<Option<String>> {
        self.read_data_point(&name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CapabilityDenied, Grants, HostError, MAX_LOG_BYTES, Storage};
    use omnirt_manifest::Capability;
    use std::sync::Arc;

    #[test]
    fn component_calls_share_grants_and_quotas() {
        let requested = [Capability::Storage, Capability::PersonFullName].into();
        let mut host = HostState::new(
            Grants::new(&requested, &Default::default()),
            Some(Storage::new().for_app("sample")),
            Default::default(),
            Arc::new(|_| {}),
            Arc::new(std::time::SystemTime::now),
        );
        assert!(
            storage::Host::get(&mut host, vec![1])
                .unwrap_err()
                .is::<CapabilityDenied>()
        );
        assert!(
            data_points::Host::get(&mut host, "person.full_name".into())
                .unwrap_err()
                .is::<CapabilityDenied>()
        );
        host.grants = Grants::new(&requested, &requested);
        assert_eq!(
            data_points::Host::get(&mut host, "person.full_name".into()).unwrap(),
            None
        );
        assert!(matches!(
            storage::Host::set(&mut host, vec![], vec![]).unwrap(),
            Err(storage::StorageError::InvalidKey)
        ));
        assert!(matches!(
            storage::Host::set(&mut host, vec![1], vec![0; crate::storage::MAX_APP_BYTES]).unwrap(),
            Err(storage::StorageError::QuotaExceeded)
        ));
        storage::Host::set(&mut host, vec![255], vec![0, 255])
            .unwrap()
            .unwrap();
        assert_eq!(
            storage::Host::get(&mut host, vec![255]).unwrap(),
            Some(vec![0, 255])
        );
        assert!(matches!(
            storage::Host::delete(&mut host, vec![]).unwrap(),
            Err(storage::StorageError::InvalidKey)
        ));
        assert!(
            storage::Host::delete(&mut host, vec![255])
                .unwrap()
                .unwrap()
        );
        logging::Host::log(&mut host, "a".repeat(MAX_LOG_BYTES)).unwrap();
        assert!(matches!(
            logging::Host::log(&mut host, "b".into())
                .unwrap_err()
                .downcast_ref::<HostError>(),
            Some(HostError::LogLimit)
        ));
    }
}
