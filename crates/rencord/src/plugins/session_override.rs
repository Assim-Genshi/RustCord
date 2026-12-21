//! Temporary setting override with ownership and restoration.
#[derive(Debug)]
pub struct SessionOverride<T> {
    active: bool,
    owned: Option<(T, T)>,
}

impl<T> Default for SessionOverride<T> {
    fn default() -> Self {
        Self { active: false, owned: None }
    }
}

impl<T: Clone + PartialEq> SessionOverride<T> {
    /// None target ends the session. Manual changes relinquish ownership
    /// for the rest of the session, including a rejected status update.
    pub fn update(&mut self, current: T, target: Option<T>) -> Option<T> {
        if let Some((_, applied)) = &self.owned {
            if &current != applied {
                self.owned = None;
            }
        }
        match target {
            None => {
                self.active = false;
                self.owned.take().map(|(before, _)| before)
            }
            Some(target) if !self.active => {
                self.active = true;
                if current == target { return None; }
                self.owned = Some((current, target.clone()));
                Some(target)
            }
            Some(target) => {
                let (_, applied) = self.owned.as_mut()?;
                if *applied == target { return None; }
                *applied = target.clone();
                Some(target)
            }
        }
    }

    /// The setting before the automatic change, if still owned.
    pub fn original(&self, current: &T) -> Option<&T> {
        self.owned.as_ref().filter(|(_, applied)| applied == current).map(|(before, _)| before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restores_and_respects_manual_changes() {
        let mut s = SessionOverride::default();
        assert_eq!(s.update("online", Some("dnd")), Some("dnd"));
        assert_eq!(s.update("dnd", Some("dnd")), None);
        assert_eq!(s.update("dnd", None), Some("online"));
        assert_eq!(s.update("online", Some("dnd")), Some("dnd"));
        assert_eq!(s.update("idle", Some("dnd")), None);
        assert_eq!(s.update("idle", None), None);
    }

    #[test]
    fn already_set_is_not_owned_and_target_can_change() {
        let mut s = SessionOverride::default();
        assert_eq!(s.update("dnd", Some("dnd")), None);
        assert_eq!(s.update("dnd", None), None);
        assert_eq!(s.update("online", Some("dnd")), Some("dnd"));
        assert_eq!(s.update("dnd", Some("idle")), Some("idle"));
        assert_eq!(s.update("idle", None), Some("online"));
    }
}
