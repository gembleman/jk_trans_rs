use super::chain_hir::{
    ArmForm, BlockBody, CaseStmt, ChainCond, ChainSpan, ChainStmt, ElseBranch, IfStmt,
    SharedStagesStmt, SliceScope, StageStmt,
};
use super::chain_cond_parse::{NESTING_LIMIT, NESTING_MESSAGE};
use super::chain_parse::{Surface, parse_surface};
use super::chain_stmt_hir::Word;
use super::error::{Result, UnifiedError};

const UNCLOSED_MESSAGE: &str = "unclosed block (missing `}`)";

pub(super) struct ChainBody {
    pub stmts: Vec<ChainStmt>,
    pub close: ChainSpan,
}

enum BlockHead {
    If {
        span: ChainSpan,
        cond: ChainCond,
    },
    Case {
        span: ChainSpan,
        scope: SliceScope,
    },
    Stage {
        span: ChainSpan,
        name: Word,
        scope: Option<SliceScope>,
    },
    Shared {
        span: ChainSpan,
    },
}

impl BlockHead {
    fn span(&self) -> ChainSpan {
        match self {
            BlockHead::If { span, .. }
            | BlockHead::Case { span, .. }
            | BlockHead::Stage { span, .. }
            | BlockHead::Shared { span } => *span,
        }
    }
}

struct Frame {
    head: BlockHead,
    body: Vec<ChainStmt>,
    finished_then: Option<(ChainSpan, Vec<ChainStmt>)>,
}

#[derive(Default)]
struct BodyBuilder {
    root: Vec<ChainStmt>,
    stack: Vec<Frame>,
    close: Option<ChainSpan>,
}

fn holds_stage(stmts: &[ChainStmt]) -> bool {
    stmts.iter().any(|stmt| match stmt {
        ChainStmt::Stage(_) | ChainStmt::SharedStages(_) => true,
        ChainStmt::If(branch) => {
            holds_stage(&branch.then_body)
                || branch
                    .otherwise
                    .as_ref()
                    .is_some_and(|other| holds_stage(&other.body))
        }
        ChainStmt::Case(case) => {
            matches!(&case.form, ArmForm::Block(block) if holds_stage(&block.body))
        }
        ChainStmt::Bind(_)
        | ChainStmt::When(_)
        | ChainStmt::Done(_)
        | ChainStmt::Apply(_)
        | ChainStmt::Let(_)
        | ChainStmt::Ops(_)
        | ChainStmt::Outcome(_) => false,
    })
}

fn holds_nested_stage(stage: &StageStmt) -> bool {
    matches!(&stage.form, ArmForm::Block(block) if holds_stage(&block.body))
}

fn is_prelude_line(stmt: &ChainStmt) -> bool {
    matches!(stmt, ChainStmt::When(_) | ChainStmt::Let(_))
}

fn shared_stages(span: ChainSpan, body: Vec<ChainStmt>, close: ChainSpan) -> Result<ChainStmt> {
    let mut prelude = Vec::new();
    let mut stages: Vec<StageStmt> = Vec::new();
    for stmt in body {
        let span = stmt.span();
        if is_prelude_line(&stmt) {
            if !stages.is_empty() {
                return Err(UnifiedError::at(span, "write when·let lines inside `stage {` before stage"));
            }
            prelude.push(stmt);
            continue;
        }
        match stmt {
            ChainStmt::Stage(stage) if !holds_nested_stage(&stage) => stages.push(stage),
            ChainStmt::Stage(_) | ChainStmt::SharedStages(_) => {
                return Err(UnifiedError::at(span, "`stage {` or a two-level stage cannot be used inside `stage {`"));
            }
            _ => {
                return Err(UnifiedError::at(span, "only when·let lines and stage are used inside `stage {`"));
            }
        }
    }
    if stages.is_empty() {
        return Err(UnifiedError::at(span, "no stage inside `stage {`"));
    }
    Ok(ChainStmt::SharedStages(SharedStagesStmt {
        span,
        prelude,
        stages,
        close,
    }))
}

fn finish_frame(frame: Frame, close: ChainSpan) -> Result<ChainStmt> {
    let Frame {
        head,
        body,
        finished_then,
    } = frame;
    match head {
        BlockHead::If { span, cond } => {
            let (then_body, otherwise) = match finished_then {
                Some((else_span, then_body)) => (
                    then_body,
                    Some(ElseBranch {
                        span: else_span,
                        body,
                    }),
                ),
                None => (body, None),
            };
            Ok(ChainStmt::If(IfStmt {
                span,
                cond,
                then_body,
                otherwise,
                close,
            }))
        }
        BlockHead::Case { span, scope } => {
            let form = ArmForm::Block(BlockBody { body, close });
            Ok(ChainStmt::Case(CaseStmt { span, scope, form }))
        }
        BlockHead::Stage { span, name, scope } => {
            let form = ArmForm::Block(BlockBody { body, close });
            Ok(ChainStmt::Stage(StageStmt {
                span,
                name,
                scope,
                form,
            }))
        }
        BlockHead::Shared { span } => shared_stages(span, body, close),
    }
}

impl BodyBuilder {
    fn sink(&mut self) -> &mut Vec<ChainStmt> {
        match self.stack.last_mut() {
            Some(frame) => &mut frame.body,
            None => &mut self.root,
        }
    }

    fn open(&mut self, head: BlockHead) -> Result<()> {
        if self.stack.len() >= NESTING_LIMIT {
            return Err(UnifiedError::at(head.span(), NESTING_MESSAGE));
        }
        self.stack.push(Frame {
            head,
            body: Vec::new(),
            finished_then: None,
        });
        Ok(())
    }

    fn start_else(&mut self, span: ChainSpan) -> Result<()> {
        let frame = self.stack.last_mut().filter(|frame| {
            matches!(frame.head, BlockHead::If { .. }) && frame.finished_then.is_none()
        });
        let Some(frame) = frame else {
            return Err(UnifiedError::at(span, "`} else {` is used only right after the first branch of an if block"));
        };
        frame.finished_then = Some((span, std::mem::take(&mut frame.body)));
        Ok(())
    }

    fn close_block(&mut self, span: ChainSpan) -> Result<()> {
        let Some(frame) = self.stack.pop() else {
            self.close = Some(span);
            return Ok(());
        };
        let stmt = finish_frame(frame, span)?;
        self.sink().push(stmt);
        Ok(())
    }

    fn push(&mut self, surface: Surface) -> Result<()> {
        match surface {
            Surface::Stmt(stmt) => self.sink().push(stmt),
            Surface::OpenIf { span, cond } => self.open(BlockHead::If { span, cond })?,
            Surface::OpenCase { span, scope } => self.open(BlockHead::Case { span, scope })?,
            Surface::OpenStage { span, name, scope } => {
                self.open(BlockHead::Stage { span, name, scope })?
            }
            Surface::OpenShared { span } => self.open(BlockHead::Shared { span })?,
            Surface::Else(span) => self.start_else(span)?,
            Surface::Close(span) => self.close_block(span)?,
        }
        Ok(())
    }

    fn finish(self, head: ChainSpan) -> Result<ChainBody> {
        if let Some(frame) = self.stack.last() {
            return Err(UnifiedError::at(frame.head.span(), UNCLOSED_MESSAGE));
        }
        match self.close {
            Some(close) => Ok(ChainBody {
                stmts: self.root,
                close,
            }),
            None => Err(UnifiedError::at(head, UNCLOSED_MESSAGE)),
        }
    }
}

pub(super) fn parse_chain_body(head: ChainSpan, rows: &[&str]) -> Result<ChainBody> {
    let mut builder = BodyBuilder::default();
    for (offset, raw) in rows.iter().enumerate() {
        let line = head.line + 1 + offset;
        let Some(surface) = parse_surface(line, raw)? else {
            continue;
        };
        if builder.close.is_some() {
            let column = raw.len() - raw.trim_start().len();
            let span = ChainSpan { line, column, len: raw.trim().len() };
            return Err(UnifiedError::at(span, "more lines after the `}` that closes the block"));
        }
        builder.push(surface)?;
    }
    builder.finish(head)
}
