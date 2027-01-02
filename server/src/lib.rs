//! A language server for Ogre files, which `ogre lsp` runs.
//!
//! Messages are handled in order on one thread. Checking waits for a pause in the typing, so
//! that it doesn't repeat for every letter.

mod analysis;
mod answers;
mod outline;
mod positions;
mod rename;

use answers::{Document, legend};
use checker::Problem;
use lsp_server::{Connection, ErrorCode, Message, Notification, Request, Response, ResponseError};
use lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, Exit,
    Notification as NotificationKind, PublishDiagnostics,
};
use lsp_types::request::{
    DocumentSymbolRequest, Formatting, GotoDefinition, HoverRequest, InlayHintRequest,
    PrepareRenameRequest, References, Rename, Request as RequestKind, SemanticTokensFullRequest,
};
use lsp_types::{
    Diagnostic, DiagnosticRelatedInformation, DiagnosticSeverity, HoverProviderCapability,
    Location, OneOf, PublishDiagnosticsParams, RenameOptions, SemanticTokensFullOptions,
    SemanticTokensOptions, ServerCapabilities, TextDocumentSyncCapability, TextDocumentSyncKind,
    Uri, WorkDoneProgressOptions, WorkspaceEdit,
};
use positions::range;
use std::collections::HashMap;
use std::error::Error;
use std::time::Duration;
use syntax::{LintLevels, Severity};

type AnyError = Box<dyn Error + Send + Sync>;

/// How long to wait for another change before checking.
const PAUSE: Duration = Duration::from_millis(100);

struct Server {
    connection: Connection,
    /// The open files, by the text of their address.
    documents: HashMap<String, Document>,
    /// Whether the editor can show other places that a problem is about.
    shows_related: bool,
    lints: LintLevels,
}

/// Serves an editor over standard input and output until it asks to stop. Returns whether it
/// did that in the right order.
/// # Errors
/// Returns an error if the editor stops following the protocol.
pub fn run(lints: LintLevels) -> Result<bool, AnyError> {
    let (connection, threads) = Connection::stdio();
    let capabilities = serde_json::to_value(capabilities())?;
    let parameters = connection.initialize(capabilities)?;
    // Only this is read, so that a capability from a newer protocol can't cause an error.
    let shows_related = parameters
        .pointer("/capabilities/textDocument/publishDiagnostics/relatedInformation")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let server = Server {
        connection,
        documents: HashMap::new(),
        shows_related,
        lints,
    };
    let succeeded = server.serve()?;
    threads.join()?;
    Ok(succeeded)
}

fn capabilities() -> ServerCapabilities {
    ServerCapabilities {
        text_document_sync: Some(TextDocumentSyncCapability::Kind(TextDocumentSyncKind::FULL)),
        document_formatting_provider: Some(OneOf::Left(true)),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        definition_provider: Some(OneOf::Left(true)),
        references_provider: Some(OneOf::Left(true)),
        rename_provider: Some(OneOf::Right(RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: WorkDoneProgressOptions::default(),
        })),
        document_symbol_provider: Some(OneOf::Left(true)),
        semantic_tokens_provider: Some(
            SemanticTokensOptions {
                legend: legend(),
                full: Some(SemanticTokensFullOptions::Bool(true)),
                ..SemanticTokensOptions::default()
            }
            .into(),
        ),
        inlay_hint_provider: Some(OneOf::Left(true)),
        ..ServerCapabilities::default()
    }
}

impl Server {
    fn serve(mut self) -> Result<bool, AnyError> {
        loop {
            let message = if self.documents.values().all(|document| document.is_checked) {
                self.connection.receiver.recv().ok()
            } else {
                match self.connection.receiver.recv_timeout(PAUSE) {
                    Ok(message) => Some(message),
                    Err(error) if error.is_timeout() => {
                        self.check()?;
                        continue;
                    }
                    Err(_) => None,
                }
            };
            match message {
                Some(Message::Request(request)) => {
                    if self.connection.handle_shutdown(&request)? {
                        return Ok(true);
                    }
                    let response = self.answer(request);
                    self.connection.sender.send(response.into())?;
                }
                Some(Message::Notification(notification)) => {
                    if notification.method == Exit::METHOD {
                        return Ok(false);
                    }
                    self.notice(notification)?;
                }
                // The server never asks anything.
                Some(Message::Response(_)) => {}
                None => return Ok(false),
            }
        }
    }

    fn answer(&self, request: Request) -> Response {
        let Request { id, method, params } = request;
        let result = match method.as_str() {
            Formatting::METHOD => reply::<Formatting>(params, |params| {
                self.document(&params.text_document.uri)?.format()
            }),
            HoverRequest::METHOD => reply::<HoverRequest>(params, |params| {
                let at = params.text_document_position_params;
                Ok(self.document(&at.text_document.uri)?.hover(at.position))
            }),
            GotoDefinition::METHOD => reply::<GotoDefinition>(params, |params| {
                let at = params.text_document_position_params;
                let document = self.document(&at.text_document.uri)?;
                Ok(document.definition(at.position).map(Into::into))
            }),
            References::METHOD => reply::<References>(params, |params| {
                let at = params.text_document_position;
                let document = self.document(&at.text_document.uri)?;
                Ok(document.uses(at.position, params.context.include_declaration))
            }),
            PrepareRenameRequest::METHOD => reply::<PrepareRenameRequest>(params, |at| {
                self.document(&at.text_document.uri)?.renamed(at.position)
            }),
            Rename::METHOD => reply::<Rename>(params, |params| {
                let at = params.text_document_position;
                let document = self.document(&at.text_document.uri)?;
                let edits = document.rename(at.position, &params.new_name)?;
                Ok(edits.map(|edits| {
                    WorkspaceEdit::new([(document.uri.clone(), edits)].into_iter().collect())
                }))
            }),
            DocumentSymbolRequest::METHOD => reply::<DocumentSymbolRequest>(params, |params| {
                let document = self.document(&params.text_document.uri)?;
                Ok(Some(document.outline().into()))
            }),
            SemanticTokensFullRequest::METHOD => {
                reply::<SemanticTokensFullRequest>(params, |params| {
                    let document = self.document(&params.text_document.uri)?;
                    Ok(Some(document.colours().into()))
                })
            }
            InlayHintRequest::METHOD => reply::<InlayHintRequest>(params, |params| {
                let document = self.document(&params.text_document.uri)?;
                Ok(Some(document.hints(params.range)))
            }),
            _ => Err(failure(
                ErrorCode::MethodNotFound,
                format!("unknown request `{method}`"),
            )),
        };
        Response {
            id,
            response_result: result,
        }
    }

    fn notice(&mut self, notification: Notification) -> Result<(), AnyError> {
        let Notification { method, params } = notification;
        match method.as_str() {
            DidOpenTextDocument::METHOD => {
                let opened = read::<DidOpenTextDocument>(params)?.text_document;
                self.update(opened.uri, opened.version, opened.text);
            }
            DidChangeTextDocument::METHOD => {
                let mut changed = read::<DidChangeTextDocument>(params)?;
                // Each change has the whole source, so only the last one matters.
                if let Some(change) = changed.content_changes.pop() {
                    let document = changed.text_document;
                    self.update(document.uri, document.version, change.text);
                }
            }
            DidCloseTextDocument::METHOD => {
                let uri = read::<DidCloseTextDocument>(params)?.text_document.uri;
                if self.documents.remove(uri.as_str()).is_some() {
                    self.publish(PublishDiagnosticsParams::new(uri, Vec::new(), None))?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn update(&mut self, uri: Uri, version: i32, source: String) {
        let document = Document::new(uri, version, source, self.lints);
        self.documents
            .insert(document.uri.as_str().to_owned(), document);
    }

    /// Checks the files that changed, and sends their problems.
    fn check(&mut self) -> Result<(), AnyError> {
        let mut results = Vec::new();
        for document in self.documents.values_mut() {
            if !document.is_checked {
                document.is_checked = true;
                let diagnostics = document
                    .analysis()
                    .problems
                    .iter()
                    .map(|problem| diagnostic(document, problem, self.shows_related))
                    .collect();
                results.push(PublishDiagnosticsParams::new(
                    document.uri.clone(),
                    diagnostics,
                    Some(document.version),
                ));
            }
        }
        for result in results {
            self.publish(result)?;
        }
        Ok(())
    }

    fn publish(&self, params: PublishDiagnosticsParams) -> Result<(), AnyError> {
        let notification = Notification::new(PublishDiagnostics::METHOD.to_owned(), params);
        self.connection.sender.send(notification.into())?;
        Ok(())
    }

    fn document(&self, uri: &Uri) -> Result<&Document, ResponseError> {
        self.documents.get(uri.as_str()).ok_or_else(|| {
            let message = format!("`{}` isn't open", uri.as_str());
            failure(ErrorCode::InvalidParams, message)
        })
    }
}

fn read<N: NotificationKind>(params: serde_json::Value) -> Result<N::Params, AnyError> {
    serde_json::from_value(params)
        .map_err(|error| format!("invalid `{}`: {error}", N::METHOD).into())
}

fn reply<R: RequestKind>(
    params: serde_json::Value,
    answer: impl FnOnce(R::Params) -> Result<R::Result, ResponseError>,
) -> Result<serde_json::Value, ResponseError> {
    let params = serde_json::from_value(params)
        .map_err(|error| failure(ErrorCode::InvalidParams, error.to_string()))?;
    serde_json::to_value(answer(params)?)
        .map_err(|error| failure(ErrorCode::InternalError, error.to_string()))
}

fn failure(code: ErrorCode, message: String) -> ResponseError {
    ResponseError {
        code: code as i32,
        message,
        data: None,
    }
}

fn diagnostic(document: &Document, problem: &Problem, shows_related: bool) -> Diagnostic {
    let source = &document.source;
    let related = problem.earlier.filter(|_| shows_related).map(|earlier| {
        vec![DiagnosticRelatedInformation {
            location: Location::new(document.uri.clone(), range(source, earlier)),
            message: "the other one is here".to_owned(),
        }]
    });
    Diagnostic {
        range: range(source, problem.span),
        severity: Some(match problem.severity {
            Severity::Error => DiagnosticSeverity::ERROR,
            Severity::Warning => DiagnosticSeverity::WARNING,
        }),
        source: Some("ogre".to_owned()),
        message: if related.is_some() {
            problem.message.clone()
        } else {
            problem.full_message()
        },
        related_information: related,
        ..Diagnostic::default()
    }
}
