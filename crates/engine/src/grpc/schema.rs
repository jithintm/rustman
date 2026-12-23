//! Descriptor pools, from .proto files or from server reflection (v1, then v1alpha).
use std::collections::{BTreeMap, HashSet, btree_map::Entry};
use std::path::{Path, PathBuf};

use prost::Message;
use prost::bytes::Bytes;
use prost_reflect::{DescriptorPool, FileDescriptor};
use prost_types::FileDescriptorProto;
use protox::file::{FileResolver, GoogleFileResolver};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::{Code, Status, Streaming};

use super::transport::{Client, chain};

const MAX_FILES: usize = 2000;

pub fn is_reflection(service: &str) -> bool {
    service.starts_with("grpc.reflection.")
}

pub async fn compile(paths: Vec<String>) -> Result<DescriptorPool, String> {
    tokio::task::spawn_blocking(move || compile_blocking(&paths))
        .await
        .map_err(|e| format!("Reading the .proto files failed: {e}"))?
}

/// The import root of a file is unknown: its directory or any parent. A file must get the
/// same name whether it is opened directly or imported, so try each level as the root.
fn compile_blocking(paths: &[String]) -> Result<DescriptorPool, String> {
    let files = paths
        .iter()
        .map(|p| Path::new(p).canonicalize().map_err(|e| format!("Cannot read {p}: {e}")))
        .collect::<Result<Vec<PathBuf>, _>>()?;
    let ancestors: Vec<Vec<&Path>> = files.iter().map(|f| f.ancestors().skip(1).take(8).collect()).collect();
    let mut first_error = None;
    for level in 0..ancestors.iter().map(Vec::len).max().unwrap_or(0) {
        let preferred = ancestors.iter().filter_map(|a| a.get(level).or(a.last()));
        let mut includes: Vec<&Path> = vec![];
        for dir in preferred.chain(ancestors.iter().flatten()) {
            if !includes.contains(dir) {
                includes.push(dir);
            }
        }
        let compiled = protox::Compiler::new(includes).and_then(|mut c| {
            c.include_imports(true).open_files(&files)?;
            Ok(c.descriptor_pool())
        });
        match compiled {
            Ok(pool) => return Ok(pool),
            Err(e) => first_error.get_or_insert(e),
        };
    }
    Err(match first_error {
        Some(e) => format!("Cannot compile the .proto files: {e:?}"),
        None => "No .proto files to compile".into(),
    })
}

#[derive(Clone, PartialEq, Message)]
struct Ask {
    #[prost(oneof = "Query", tags = "3, 4, 7")]
    query: Option<Query>,
}
#[derive(Clone, PartialEq, prost::Oneof)]
enum Query {
    #[prost(string, tag = "3")]
    File(String),
    #[prost(string, tag = "4")]
    Symbol(String),
    #[prost(string, tag = "7")]
    Services(String),
}
#[derive(Clone, PartialEq, Message)]
struct Reply {
    #[prost(message, optional, tag = "2")]
    original: Option<Ask>,
    #[prost(oneof = "Answer", tags = "4, 6, 7")]
    answer: Option<Answer>,
}
#[derive(Clone, PartialEq, prost::Oneof)]
enum Answer {
    #[prost(message, tag = "4")]
    Files(Files),
    #[prost(message, tag = "6")]
    Services(Services),
    #[prost(message, tag = "7")]
    Error(Failure),
}
#[derive(Clone, PartialEq, Message)]
struct Files {
    #[prost(bytes = "vec", repeated, tag = "1")]
    file: Vec<Vec<u8>>,
}
#[derive(Clone, PartialEq, Message)]
struct Services {
    #[prost(message, repeated, tag = "1")]
    service: Vec<Service>,
}
#[derive(Clone, PartialEq, Message)]
struct Service {
    #[prost(string, tag = "1")]
    name: String,
}
#[derive(Clone, PartialEq, Message)]
struct Failure {
    #[prost(int32, tag = "1")]
    code: i32,
    #[prost(string, tag = "2")]
    message: String,
}

/// The mock server's side of reflection: one encoded question in, one encoded answer out.
pub fn answer(pool: &DescriptorPool, question: &[u8]) -> Result<Vec<u8>, prost::DecodeError> {
    let ask = Ask::decode(question)?;
    let failure = |code, message: String| Answer::Error(Failure { code, message });
    let answer = match &ask.query {
        Some(Query::Services(_)) => Answer::Services(Services { service: pool.services().map(|s| Service { name: s.full_name().into() }).collect() }),
        Some(Query::File(name)) => pool.get_file_by_name(name).map(with_imports).unwrap_or_else(|| failure(5, format!("File not found: {name}"))),
        Some(Query::Symbol(name)) => file_of(pool, name).map(with_imports).unwrap_or_else(|| failure(5, format!("Symbol not found: {name}"))),
        None => failure(12, "The mock server does not answer questions about extensions".into()),
    };
    Ok(Reply { original: Some(ask), answer: Some(answer) }.encode_to_vec())
}
fn file_of(pool: &DescriptorPool, name: &str) -> Option<FileDescriptor> {
    let service = |n: &str| pool.get_service_by_name(n).map(|s| s.parent_file());
    let method = || name.rsplit_once('.').and_then(|(s, m)| pool.get_service_by_name(s).filter(|s| s.methods().any(|x| x.name() == m))).map(|s| s.parent_file());
    service(name).or_else(|| pool.get_message_by_name(name).map(|m| m.parent_file())).or_else(|| pool.get_enum_by_name(name).map(|e| e.parent_file())).or_else(method)
}
fn with_imports(file: FileDescriptor) -> Answer {
    let (mut names, mut files, mut next) = (HashSet::new(), vec![], vec![file]);
    while let Some(file) = next.pop() {
        if names.insert(file.name().to_string()) {
            next.extend(file.dependencies());
            files.push(file.encode_to_vec());
        }
    }
    Answer::Files(Files { file: files })
}

enum Failed {
    Unimplemented,
    Other(String),
}
impl From<String> for Failed {
    fn from(s: String) -> Self {
        Failed::Other(s)
    }
}
fn status_error(status: Status) -> Failed {
    match status.code() {
        Code::Unimplemented => Failed::Unimplemented,
        code => Failed::Other(format!("Server reflection failed: {code:?}: {}", chain(&status))),
    }
}

/// One reflection stream: each question gets one answer.
struct Session {
    path: String,
    stream: Option<(mpsc::Sender<Vec<u8>>, Streaming<Bytes>)>,
}
impl Session {
    async fn ask(&mut self, client: &mut Client, query: Query) -> Result<Answer, Failed> {
        let question = Ask { query: Some(query) }.encode_to_vec();
        let closed = || Failed::Other("The server closed the reflection stream early".into());
        if let Some((tx, _)) = &self.stream {
            // A send error means the stream ended; the read below says why.
            let _ = tx.send(question).await;
        } else {
            let (tx, rx) = mpsc::channel(1);
            tx.send(question).await.map_err(|_| closed())?;
            let response = client.stream(&self.path, ReceiverStream::new(rx)).await?.map_err(status_error)?;
            self.stream = Some((tx, response.into_inner()));
        }
        let (_, replies) = self.stream.as_mut().ok_or_else(closed)?;
        let bytes = replies.message().await.map_err(status_error)?.ok_or_else(closed)?;
        let reply = Reply::decode(bytes).map_err(|e| format!("The server sent an invalid reflection reply: {e}"))?;
        reply.answer.ok_or_else(|| Failed::Other("The server sent an empty reflection reply".into()))
    }
}

/// Loads the schema of one service, or of all of them.
pub async fn reflect(client: &mut Client, only: Option<&str>) -> Result<DescriptorPool, String> {
    for version in ["v1", "v1alpha"] {
        match reflect_with(client, version, only).await {
            Ok(pool) => return Ok(pool),
            Err(Failed::Other(e)) => return Err(e),
            Err(Failed::Unimplemented) => {}
        }
    }
    Err("The server does not support reflection. Add its .proto files instead".into())
}

fn collect(files: &mut BTreeMap<String, FileDescriptorProto>, found: Files) -> Result<(), String> {
    for bytes in found.file {
        let file = FileDescriptorProto::decode(bytes.as_slice())
            .map_err(|e| format!("The server sent an invalid file descriptor: {e}"))?;
        files.entry(file.name().into()).or_insert(file);
    }
    if files.len() > MAX_FILES {
        return Err("The server sent too many descriptor files".into());
    }
    Ok(())
}

async fn reflect_with(client: &mut Client, version: &str, only: Option<&str>) -> Result<DescriptorPool, Failed> {
    let path = format!("/grpc.reflection.{version}.ServerReflection/ServerReflectionInfo");
    let mut session = Session { path, stream: None };
    let services = match only {
        Some(name) => vec![name.to_string()],
        None => match session.ask(client, Query::Services("*".into())).await? {
            Answer::Services(list) => list.service.into_iter().map(|s| s.name).filter(|n| !is_reflection(n)).collect(),
            Answer::Error(e) => return Err(format!("Reflection could not list services: {} (code {})", e.message, e.code).into()),
            Answer::Files(_) => return Err("The server sent the wrong reflection reply".to_string().into()),
        },
    };

    let mut files = BTreeMap::new();
    for service in &services {
        match session.ask(client, Query::Symbol(service.clone())).await? {
            Answer::Files(found) => collect(&mut files, found)?,
            Answer::Error(e) => return Err(format!("Reflection failed for {service}: {} (code {})", e.message, e.code).into()),
            Answer::Services(_) => return Err("The server sent the wrong reflection reply".to_string().into()),
        }
    }

    let mut asked = HashSet::new();
    loop {
        let missing = files.values().flat_map(|f| &f.dependency).find(|d| !files.contains_key(*d)).cloned();
        let Some(name) = missing else { break };
        let failure = match asked.insert(name.clone()) {
            true => match session.ask(client, Query::File(name.clone())).await? {
                Answer::Files(found) => {
                    collect(&mut files, found)?;
                    None
                }
                Answer::Error(e) => Some(format!("{} (code {})", e.message, e.code)),
                Answer::Services(_) => Some("wrong reply".into()),
            },
            false => Some("not returned".into()),
        };
        if let Entry::Vacant(slot) = files.entry(name) {
            // Some servers leave out the well-known types; protox ships them.
            let bundled = GoogleFileResolver::new().open_file(slot.key()).map_err(|_| {
                let why = failure.unwrap_or_else(|| "not returned".into());
                format!("Reflection could not provide the imported file {}: {why}", slot.key())
            })?;
            slot.insert(bundled.file_descriptor_proto().clone());
        }
    }

    let mut pool = DescriptorPool::new();
    pool.add_file_descriptor_protos(files.into_values())
        .map_err(|e| format!("The server's descriptors are inconsistent: {e}"))?;
    if let Some(absent) = services.iter().find(|s| pool.get_service_by_name(s).is_none()) {
        return Err(format!("Reflection did not return the definition of service {absent}").into());
    }
    Ok(pool)
}
