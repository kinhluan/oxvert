use std::any::{Any, TypeId};
use std::collections::HashMap;

/// Values owned by one context id. The handle checks the current context before use.
#[derive(Default)]
pub struct LocalMap {
    values: HashMap<TypeId, Box<dyn Any>>,
}

impl LocalMap {
    pub fn insert<T: 'static>(&mut self, value: T) {
        self.values.insert(TypeId::of::<T>(), Box::new(value));
    }

    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.values
            .get(&TypeId::of::<T>())
            .and_then(|value| value.downcast_ref::<T>())
    }

    pub(crate) fn into_values(self) -> impl Iterator<Item = Box<dyn Any>> {
        self.values.into_values()
    }
}
