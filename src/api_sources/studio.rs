//! Short-lived test sessions for the Studio connection builder. The control
//! loop only deals with bounded display rows and source definitions.
use super::{
    fields::Tree,
    scheduler::Job,
    store::{Draft, Edit, Source, Store},
    transport::{ApiTransport, Https},
    *,
};
use std::{collections::BTreeMap, path::Path as Dir, sync::Arc, time::Instant};
use underglow::{
    control::api::{Command, Form, Guard, PAGE, Reply, SavedField, Session, Summary, Ticket},
    setup::SetupDocument,
    setup_library::SetupLibrary,
};

const TTL: Duration = Duration::from_secs(300);
const MAX_SESSIONS: usize = 4;

enum State {
    Pending(Job<Tree>),
    Finished(Result<Tree>, u64),
}
struct Test {
    started: Instant,
    ticket: Ticket,
    draft: Draft,
    state: State,
    delivered: usize,
}

#[derive(Default)]
pub(crate) struct Builder {
    tests: BTreeMap<String, Test>,
    // A cancelled job holds this token until its worker exits. Leave room for
    // scheduled live work in the process-wide worker budget.
    worker: Arc<()>,
}

fn settings(source: &Source) -> Form {
    Form {
        name: source.name.clone(),
        endpoint: source.request.endpoint.clone(),
        query: source.request.query.clone(),
        interval_seconds: source.request.interval_seconds,
        weather: source.request.weather,
    }
}

pub(super) fn fixture(request: &Request) -> Result<Document> {
    let data: &[u8] = match request.endpoint.as_str() {
        "https://api.open-meteo.com/v1/forecast" => {
            include_bytes!("../../tests/fixtures/open_meteo_current.json")
        }
        "https://example.org/readings" => include_bytes!("../../tests/fixtures/api-series.json"),
        _ => return Err(Error::Fixture),
    };
    Document::parse(data)
}

pub(crate) fn simulation() -> bool {
    cfg!(test) || crate::sdk::hardware_disabled() || std::env::var_os("CI").is_some()
}

struct Library<'a> {
    active: Option<&'a SetupDocument>,
    library: &'a SetupLibrary,
}

impl Library<'_> {
    fn references(&self, id: &str) -> Vec<String> {
        self.active
            .into_iter()
            .chain(&self.library.documents)
            .filter(|doc| {
                doc.fields_for(underglow::meter::FieldProvider::Api)
                    .any(|s| s.connection_id == id)
            })
            .map(|doc| doc.name.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    fn list(&self, store: &Store, saved: Option<String>) -> Result<Reply> {
        let sources = store
            .sources
            .iter()
            .map(|s| {
                Ok(Summary {
                    used_by_active: self.active.is_some_and(|doc| {
                        doc.fields_for(underglow::meter::FieldProvider::Api)
                            .any(|field| field.connection_id == s.connection_id)
                    }),
                    id: s.connection_id.clone(),
                    name: s.name.clone(),
                    host: s.request.host()?,
                    interval_seconds: s.request.interval_seconds,
                    enabled: s.approved(),
                    revision: s.revision.to_string(),
                    weather: s.request.weather,
                    field_count: s.fields.len(),
                    field_ids: s.fields.iter().map(|f| f.field_id.clone()).collect(),
                    references: self.references(&s.connection_id),
                })
            })
            .collect::<Result<_>>()?;
        Ok(Reply::List {
            sources,
            store_revision: store.revision.to_string(),
            library_revision: self.library.revision.to_string(),
            saved,
        })
    }
    fn check(&self, store: &Store, guard: &Guard) -> Result<u64> {
        let revision = store.get(&guard.id)?.revision;
        if revision.to_string() != guard.revision
            || self.library.revision.to_string() != guard.library_revision
        {
            return Err(Error::Conflict);
        }
        Ok(revision)
    }
}
impl Builder {
    pub(crate) fn advance(&mut self, now: Instant) {
        self.tests.retain(|_, test| {
            let elapsed = now.saturating_duration_since(test.started);
            if elapsed >= TTL {
                return false;
            }
            if let State::Pending(job) = &test.state
                && let Some(result) = job.result(now)
            {
                test.state = State::Finished(result, elapsed.as_millis() as u64);
            }
            true
        });
    }

    fn start(&mut self, dir: &Dir, session: Session, form: Form, host: String) -> Result<Reply> {
        if session.editor.is_empty() || session.editor.len() > 80 {
            return Err(Error::Definition);
        }
        if self
            .tests
            .get(&session.editor)
            .is_some_and(|old| old.ticket.session.revision >= session.revision)
        {
            return Err(Error::Expired);
        }
        self.tests.remove(&session.editor);
        if self.tests.len() >= MAX_SESSIONS || Arc::strong_count(&self.worker) > 1 {
            return Err(Error::Busy);
        }
        let mut request = Request {
            endpoint: form.endpoint,
            query: form.query,
            interval_seconds: form.interval_seconds,
            weather: form.weather,
            auth: Authentication::None,
        };
        let url = request.url()?;
        if url.host_str() != Some(&host) {
            return Err(Error::Destination);
        }
        request.endpoint = url[..url::Position::AfterPath].to_string();
        let ticket = Ticket {
            session,
            job: store::id("test")?,
        };
        let draft = Draft {
            name: form.name,
            request: request.clone(),
            operation_id: store::id("create")?,
            fields: vec![],
        };
        draft.validate()?;
        let transport = Https {
            dir: dir.into(),
            live: None,
        };
        let started = Instant::now();
        let token = self.worker.clone();
        let job = Job::start(started, move |cancel| {
            let _token = token;
            let document = if simulation() {
                fixture(&request)?
            } else {
                transport.fetch(&request, cancel)?
            };
            Ok(document.browser(request.weather, 4096))
        })?;
        self.tests.insert(
            ticket.session.editor.clone(),
            Test {
                ticket: ticket.clone(),
                started,
                draft,
                state: State::Pending(job),
                delivered: 0,
            },
        );
        Ok(Reply::Started { ticket })
    }

    fn test(&mut self, ticket: &Ticket) -> Result<&mut Test> {
        self.tests
            .get_mut(&ticket.session.editor)
            .filter(|t| t.ticket.session == ticket.session && t.ticket.job == ticket.job)
            .ok_or(Error::Expired)
    }

    pub(crate) fn handle(
        &mut self,
        dir: &Dir,
        active: Option<&SetupDocument>,
        library: &SetupLibrary,
        command: Command,
    ) -> std::result::Result<Reply, crate::ownership::Error> {
        self.advance(Instant::now());
        let library = Library { active, library };
        Ok(self.dispatch(dir, library, command)?)
    }

    fn dispatch(&mut self, dir: &Dir, library: Library<'_>, command: Command) -> Result<Reply> {
        match command {
            Command::TestStart {
                session,
                form,
                host,
            } => self.start(dir, session, form, host),
            Command::TestCancel { ticket } => {
                self.test(&ticket)?;
                self.tests.remove(&ticket.session.editor);
                Ok(Reply::Cancelled)
            }
            Command::TestResult { ticket, page } => {
                let t = self.test(&ticket)?;
                let State::Finished(result, elapsed) = &t.state else {
                    return Ok(Reply::Pending);
                };
                let tree = result.as_ref().map_err(|e| *e)?;
                let start = page.checked_mul(PAGE).ok_or(Error::Definition)?;
                if start > t.delivered || start >= tree.nodes.len() {
                    return Err(Error::Definition);
                }
                let end = (start + PAGE).min(tree.nodes.len());
                t.delivered = t.delivered.max(end);
                Ok(Reply::Page {
                    nodes: tree.nodes[start..end].to_vec(),
                    more: end < tree.nodes.len(),
                    truncated: tree.truncated,
                    elapsed_ms: *elapsed,
                })
            }
            command => {
                let mut store = Store::load(dir)?;
                let mut saved = None;
                match command {
                    Command::List => {}
                    Command::Details { id } => {
                        let s = store.get(&id)?;
                        return Ok(Reply::Details {
                            form: settings(s),
                            revision: s.revision.to_string(),
                            fields: s
                                .fields
                                .iter()
                                .map(|f| SavedField {
                                    id: f.field_id.clone(),
                                    path: f.selection.path.clone(),
                                    unit: f.selection.unit.as_ref().map(|u| u.expected.clone()),
                                })
                                .collect(),
                        });
                    }
                    Command::Save {
                        ticket,
                        store_revision,
                        selected,
                    } => {
                        let t = self.test(&ticket)?;
                        let State::Finished(Ok(tree), _) = &t.state else {
                            return Err(Error::Expired);
                        };
                        if !(1..=32).contains(&selected.len())
                            || selected.iter().any(|&i| i >= t.delivered)
                        {
                            return Err(Error::Definition);
                        }
                        let mut draft = t.draft.clone();
                        draft.fields = selected
                            .into_iter()
                            .map(|i| tree.select(i))
                            .collect::<Result<_>>()?;
                        draft.validate()?;
                        saved = Some(store.create_selected(
                            dir,
                            store_revision.parse().map_err(|_| Error::Conflict)?,
                            draft,
                        )?);
                    }
                    Command::Enable { guard, host } => {
                        let rev = library.check(&store, &guard)?;
                        store.edit(dir, &guard.id, rev, Edit::Enable { host })?;
                    }
                    Command::Configure {
                        guard,
                        name,
                        interval_seconds,
                    } => {
                        let rev = library.check(&store, &guard)?;
                        store.edit(
                            dir,
                            &guard.id,
                            rev,
                            Edit::Configure {
                                name,
                                interval_seconds,
                            },
                        )?;
                    }
                    Command::Disable { guard } => {
                        let rev = library.check(&store, &guard)?;
                        store.edit(dir, &guard.id, rev, Edit::Disable)?;
                    }
                    Command::Delete {
                        guard,
                        store_revision,
                    } => {
                        let rev = library.check(&store, &guard)?;
                        if store_revision != store.revision.to_string() {
                            return Err(Error::Conflict);
                        }
                        if !library.references(&guard.id).is_empty() {
                            return Err(Error::Referenced);
                        }
                        if store.get(&guard.id)?.enabled {
                            return Err(Error::Conflict);
                        }
                        store.delete(dir, &guard.id, rev)?;
                    }
                    _ => unreachable!(),
                }
                library.list(&store, saved)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::DirBuilderExt};
    use underglow::meter::{FieldSignal, Milli, NumericRange};

    #[test]
    fn only_delivered_fields_can_be_saved_and_tickets_expire() {
        let dir = std::env::temp_dir().join(store::id("ug-browser").unwrap());
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let mut builder = Builder::default();
        let bytes = serde_json::to_vec(&vec![12; PAGE + 1]).unwrap();
        let tree = Document::parse(&bytes).unwrap().browser(false, 4096);
        let started = Instant::now();
        let ticket = Ticket {
            job: "temporary".into(),
            session: Session {
                editor: "window".into(),
                revision: 1,
            },
        };
        builder.tests.insert(
            ticket.session.editor.clone(),
            Test {
                started,
                ticket: ticket.clone(),
                draft: super::super::tests::draft(),
                state: State::Finished(Ok(tree), 5),
                delivered: 0,
            },
        );
        let mut library = SetupLibrary::default();
        let mut call = |command| {
            builder.dispatch(
                &dir,
                Library {
                    active: None,
                    library: &library,
                },
                command,
            )
        };
        let read = |page| Command::TestResult {
            ticket: ticket.clone(),
            page,
        };
        let save = || Command::Save {
            ticket: ticket.clone(),
            store_revision: "0".into(),
            selected: vec![PAGE],
        };
        assert!(matches!(call(read(1)), Err(Error::Definition)));
        assert!(matches!(call(read(0)), Ok(Reply::Page { more: true, .. })));
        assert!(matches!(call(save()), Err(Error::Definition)));
        assert!(matches!(call(read(1)), Ok(Reply::Page { more: false, .. })));
        let Reply::List {
            sources,
            store_revision,
            ..
        } = call(save()).unwrap()
        else {
            panic!()
        };
        let source = &sources[0];
        builder.advance(started + TTL);
        assert!(matches!(builder.test(&ticket), Err(Error::Expired)));

        // Inactive setups also prevent deletion of a disabled source.
        let mut doc: SetupDocument =
            serde_json::from_str(include_str!("../../examples/cpu-meter.json")).unwrap();
        doc.field_signals.push(FieldSignal {
            provider: underglow::meter::FieldProvider::Api,
            id: "reading".into(),
            name: "Reading".into(),
            connection_id: source.id.clone(),
            field_id: "selected".into(),
            unit: String::new(),
            range: NumericRange::new(Milli::new(0).unwrap(), Milli::new(1000).unwrap()).unwrap(),
        });
        library.documents.push(doc);
        let command = Command::Delete {
            guard: Guard {
                id: source.id.clone(),
                revision: source.revision.clone(),
                library_revision: library.revision.to_string(),
            },
            store_revision,
        };
        assert!(matches!(
            builder.dispatch(
                &dir,
                Library {
                    active: None,
                    library: &library
                },
                command
            ),
            Err(Error::Referenced)
        ));
        fs::remove_dir_all(dir).unwrap();
    }
}
