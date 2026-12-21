use super::*;
use nexus::{
    association::{READ, SNAPSHOT},
    provider::{EventFilter, EventPage, ProjectionPage},
    ClockMode, Frontier, Observer, Provider, Revision, ServiceDescriptor,
};

/// Immutable NEXUS snapshot endpoint. The trusted host binds a single grant.
/// Hand players a public projection only. A new grant invalidates old cursors.
pub struct Snapshot {
    descriptor: ServiceDescriptor,
    observer: Observer,
    view: Catalog,
    frontier: Frontier,
}
impl Snapshot {
    pub fn new(id: &str, source: &Catalog, observer: Observer) -> Result<Self> {
        let mut view = if observer.unrestricted {
            source.clone()
        } else {
            source.public()?
        };
        view.view = Default::default();
        let mut descriptor = ServiceDescriptor::new(id, "sigil", env!("CARGO_PKG_VERSION"));
        descriptor
            .capabilities
            .extend([READ.into(), SNAPSHOT.into()]);
        descriptor.clock_mode = ClockMode::Observed;
        descriptor.schemas.push("association.query.v1".into());
        let frontier = Frontier {
            revision: Revision(view.hash()),
            cursor: 0,
            tick: 0,
        };
        Ok(Self {
            descriptor,
            observer,
            view,
            frontier,
        })
    }
    pub fn rebind(&mut self, source: &Catalog, observer: Observer) -> Result<()> {
        *self = Self::new(&self.descriptor.instance_id, source, observer)?;
        Ok(())
    }
}
impl Provider for Snapshot {
    fn describe(&self) -> ServiceDescriptor {
        self.descriptor.clone()
    }
    fn get_frontier(&self, scope: &str) -> Result<Frontier> {
        if scope != READ {
            return Err(unknown());
        }
        Ok(self.frontier.clone())
    }
    fn query_at(&self, at: Option<&Frontier>, q: &Value, obs: &Observer) -> Result<ProjectionPage> {
        if obs != &self.observer {
            return Err(err(Code::NotAuthorised, "invalid grant"));
        }
        if at.is_some_and(|at| at != &self.frontier) {
            return Err(err(Code::StaleCursor, "snapshot replaced"));
        }
        Ok(ProjectionPage {
            frontier: self.frontier.clone(),
            items: vec![query(&self.view, q)?],
        })
    }
    fn read_events(
        &self,
        _: &str,
        _: u64,
        _: Option<u64>,
        _: &EventFilter,
        _: &Observer,
        _: usize,
    ) -> Result<EventPage> {
        Err(err(Code::Unsupported, "immutable snapshot, poll frontier"))
    }
}
