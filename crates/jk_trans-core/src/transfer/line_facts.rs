use super::bunsetsu::{self, Bunsetsu};
use super::context::{LineFlags, line_flags};
use super::dependency;
use super::kakari::TracedSegments;
use super::pattern_trace::{self, Outcome, Phase};
use super::token_origins::Origins;
use crate::dictionary::Dictionary;
use crate::token::Token;

pub struct LineFacts<'a> {
    pub tokens: &'a [Token],
    pub origins: Origins<'a>,
    pub segments: Vec<Bunsetsu>,
    pub heads: Vec<Option<usize>>,
    pub flags: LineFlags,
}

impl<'a> LineFacts<'a> {
    pub fn of(tokens: &'a [Token], origins: Origins<'a>, dictionary: &Dictionary) -> Self {
        let segments = bunsetsu::segment_merged(tokens, origins, dictionary);
        let heads = dependency::adnominal_heads(tokens, origins, &segments);
        trace_segments(&segments, &heads);
        let flags = line_flags(tokens, &segments, &heads);
        LineFacts { tokens, origins, segments, heads, flags }
    }

    pub fn traced_segments(&self) -> TracedSegments<'_> {
        TracedSegments { segments: &self.segments, tree: self.flags.kakari() }
    }
}

fn trace_segments(segments: &[Bunsetsu], heads: &[Option<usize>]) {
    if !pattern_trace::enabled() {
        return;
    }
    for (index, (segment, head)) in segments.iter().zip(heads).enumerate() {
        pattern_trace::record(|record| {
            record
                .phase(Phase::Merge)
                .event("segment")
                .number("seg", index)
                .interval("g", segment.span.start, segment.span.end)
                .interval("content", segment.content.start, segment.content.end)
                .interval("function", segment.function.start, segment.function.end)
                .text("rule", <&str>::from(segment.rule_id))
                .display("kind", format_args!("{:?}", segment.kind))
                .display("content_kind", format_args!("{:?}", segment.content_kind));
            match head {
                Some(head) => record.number("head_seg", *head),
                None => record.unavailable("head_seg"),
            };
            match &segment.accepted {
                Some(accepted) => record.number("accepted_len", usize::from(accepted.len)),
                None => record.unavailable("accepted_len"),
            };
            record.result(Outcome::Confirmed);
        });
    }
}
