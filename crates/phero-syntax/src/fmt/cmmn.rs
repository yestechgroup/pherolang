//! The `.cmmn` formatter: case/plan-item/roles/case-file scanners and the hoist.

use super::*;
use crate::cmmn;

impl<'src> Formatter<'src> {
    /// Like [`Formatter::run_usecases`], but for `.cmmn` files: the only
    /// recognized top-level constructs are `import` declarations and the
    /// contextual `case` blocks, canonicalized into imports → cases order
    /// by [`Formatter::hoist_cmmn_items`].
    pub(crate) fn run_cmmn(&mut self) -> String {
        self.hoist_cmmn_items();
        loop {
            let front = self.front().cloned();
            match front {
                None => break,
                Some(Node::Comment { .. }) => self.advance(),
                Some(Node::Token(token, _)) => match token {
                    Token::Import => self.scan_uc_import(),
                    Token::Ident(text) if text == cmmn::CASE => self.scan_case(),
                    _ => self.scan_top_junk_cmmn(),
                },
            }
        }
        self.finish()
    }

    /// One member of a `case` body: a `roles` block, a `case_file` block,
    /// or a plan item.
    pub(crate) fn scan_cmmn_case_item(&mut self) {
        match self.peek_tok() {
            // `version "X.Y.Z";` (CM7): the canonical `;` is emitted
            // whether or not the source had one (the statement-line rule).
            Some(Token::Version) => {
                self.advance();
                self.take_if(|token| matches!(token, Token::Str(_)));
                self.scan_cmmn_semicolon();
            }
            // `emits <Event>, ...;` on the case (CM4).
            Some(Token::Ident(text)) if text == cmmn::EMITS => self.scan_cmmn_emits(),
            // `start on <item>.<trigger>;` (pherolang#463).
            Some(Token::Ident(text))
                if text == cmmn::START && matches!(self.peek_tok_nth(1), Some(Token::On)) =>
            {
                self.advance();
                self.advance();
                self.scan_cmmn_on_part();
                self.scan_cmmn_semicolon();
            }
            // `requires: <Capability>;` on the case (CM3).
            Some(Token::Ident(text))
                if text == cmmn::REQUIRES
                    && matches!(self.peek_tok_nth(1), Some(Token::Other(':'))) =>
            {
                self.advance();
                self.bump_token();
                self.push_text(":", true);
                self.take_name();
                self.scan_cmmn_semicolon();
            }
            Some(Token::Ident(text)) if text == cmmn::ROLES => {
                self.advance();
                self.scan_body(BodyKind::CmmnRoles);
            }
            Some(Token::Ident(text)) if text == cmmn::CASE_FILE => {
                self.advance();
                self.scan_body(BodyKind::CmmnCaseFile);
            }
            Some(Token::Ident(text))
                if text == cmmn::TASK
                    || text == cmmn::SERVICE
                    || text == cmmn::DECISION
                    || text == cmmn::MILESTONE
                    || text == cmmn::TIMER
                    || text == cmmn::STAGE
                    || text == cmmn::DISCRETIONARY =>
            {
                self.scan_cmmn_plan_item();
            }
            _ => self.scan_cmmn_junk_member("expected a case member"),
        }
    }

    /// One member of a plan item body: a `performer`/`execute`/`invokes`
    /// clause, an `inputs`/`outputs` name list, an `entry`/`exit`
    /// criterion, a control flag, or (in a stage) a nested plan item.
    /// Nested items inside a non-stage body are junk — the formatter
    /// echoes them on one line, mirroring the parser's recovery.
    pub(crate) fn scan_cmmn_plan_item(&mut self) {
        match self.peek_tok() {
            Some(Token::Ident(text))
                if text == cmmn::TASK
                    || text == cmmn::SERVICE
                    || text == cmmn::DECISION
                    || text == cmmn::MILESTONE
                    || text == cmmn::TIMER
                    || text == cmmn::STAGE =>
            {
                self.advance();
                self.take_name();
                self.scan_body(BodyKind::CmmnPlan);
            }
            Some(Token::Ident(text)) if text == cmmn::DISCRETIONARY => {
                self.advance();
                match self.peek_tok() {
                    Some(Token::Ident(text))
                        if text == cmmn::TASK
                            || text == cmmn::SERVICE
                            || text == cmmn::DECISION
                            || text == cmmn::MILESTONE =>
                    {
                        self.advance();
                        self.take_name();
                        self.scan_body(BodyKind::CmmnPlan);
                    }
                    _ => self.scan_cmmn_junk_member("expected a plan item member"),
                }
            }
            Some(Token::Ident(text)) if text == cmmn::PERFORMER || text == cmmn::REQUIRES => {
                self.advance();
                if matches!(self.peek_tok(), Some(Token::Other(':'))) {
                    self.bump_token();
                    self.push_text(":", true);
                    self.take_name();
                }
                self.scan_cmmn_semicolon();
            }
            Some(Token::Ident(text)) if text == cmmn::EXECUTE => {
                self.advance();
                self.scan_qname();
                self.scan_cmmn_semicolon();
            }
            Some(Token::Ident(text)) if text == cmmn::EMITS => self.scan_cmmn_emits(),
            Some(Token::Ident(text)) if text == cmmn::INVOKES => {
                self.advance();
                self.scan_qname();
                // The optional `version compatible` / `version "X.Y.Z"`
                // pin of the decision task's reference (pherolang#154),
                // re-emitted verbatim between the name and the `;`.
                self.scan_version_pin();
                self.scan_cmmn_semicolon();
            }
            Some(Token::Ident(text)) if text == cmmn::INPUTS || text == cmmn::OUTPUTS => {
                self.advance();
                if self.cmmn_list_has_bindings() {
                    self.scan_cmmn_binding_list();
                } else {
                    self.scan_dmn_name_list(CMMN_DECISION_LIST_STOPS);
                }
            }
            Some(Token::Ident(text)) if text == cmmn::ENTRY || text == cmmn::EXIT => {
                self.advance();
                if matches!(self.peek_tok(), Some(Token::On)) {
                    self.advance();
                    loop {
                        self.scan_cmmn_on_part();
                        if matches!(self.peek_tok(), Some(Token::Comma)) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                }
                if matches!(self.peek_tok(), Some(Token::When)) {
                    self.advance();
                    self.scan_raw_parens();
                }
                self.scan_cmmn_semicolon();
            }
            // `after "<duration>";` / `repeat <n>;` of a timer (pherolang#464).
            Some(Token::Ident(text)) if text == cmmn::AFTER => {
                self.advance();
                self.take_if(|token| matches!(token, Token::Str(_)));
                self.scan_cmmn_semicolon();
            }
            Some(Token::Ident(text)) if text == cmmn::REPEAT => {
                self.advance();
                self.take_if(|token| matches!(token, Token::Int(_)));
                self.scan_cmmn_semicolon();
            }
            Some(Token::Ident(text))
                if text == cmmn::REQUIRED || text == cmmn::REPEATS || text == cmmn::AUTO =>
            {
                self.advance();
                self.scan_cmmn_semicolon();
            }
            _ => self.scan_cmmn_junk_member("expected a plan item member"),
        }
    }

    /// `true` when the braced list at the front carries a `=` binding
    /// (pherolang#467) before its `}`.
    fn cmmn_list_has_bindings(&self) -> bool {
        if !matches!(self.front(), Some(Node::Token(Token::LBrace, _))) {
            return false;
        }
        for node in &self.nodes[self.pos + 1..] {
            match node {
                Node::Token(Token::RBrace, _) => return false,
                Node::Token(Token::Eq, _) => return true,
                _ => {}
            }
        }
        false
    }

    /// An `inputs { ... }` list carrying `<parameter> = <item>.<path>`
    /// bindings (pherolang#467): inline when the source list is one line
    /// and fits, otherwise one entry per line.
    fn scan_cmmn_binding_list(&mut self) {
        let open_span = match self.front() {
            Some(Node::Token(_, span)) => *span,
            _ => return,
        };
        // Measure the entries: each is `name` or `name = a.b.c`.
        let mut entries: Vec<String> = Vec::new();
        let mut close = None;
        let mut junk = false;
        let mut index = self.pos + 1;
        while let Some(node) = self.nodes.get(index) {
            match node {
                Node::Token(Token::RBrace, span) => {
                    close = Some((index, *span));
                    break;
                }
                Node::Token(Token::Ident(text) | Token::IdentEscaped(text), _) => {
                    let escaped = matches!(node, Node::Token(Token::IdentEscaped(_), _));
                    let mut entry = format!("{}{text}", if escaped { "^" } else { "" });
                    index += 1;
                    if matches!(self.nodes.get(index), Some(Node::Token(Token::Eq, _))) {
                        entry.push_str(" =");
                        index += 1;
                        // `a(.b)*`: a segment, then a segment after each dot.
                        let mut separator = " ";
                        while let Some(Node::Token(
                            token @ (Token::Ident(text) | Token::IdentEscaped(text)),
                            _,
                        )) = self.nodes.get(index)
                        {
                            entry.push_str(separator);
                            if matches!(token, Token::IdentEscaped(_)) {
                                entry.push('^');
                            }
                            entry.push_str(text);
                            index += 1;
                            if matches!(self.nodes.get(index), Some(Node::Token(Token::Dot, _))) {
                                index += 1;
                                separator = ".";
                            } else {
                                break;
                            }
                        }
                    }
                    entries.push(entry);
                }
                _ => {
                    junk = true;
                    index += 1;
                }
            }
        }
        let region_end = close.map(|(_, span)| span.start).unwrap_or(open_span.end);
        let multiline = self.source[open_span.end..region_end.max(open_span.end)].contains('\n');
        let fits = self.line_indent * 4 + self.line.len() + 1 + entries.join(" ").len() + 4 <= 100; // the `.dmn` name-list budget
        match close {
            Some((close, _)) if !junk && !multiline && fits => {
                self.bump_token();
                self.pos = close + 1;
                self.push_text("{", false);
                for entry in &entries {
                    self.push_text(entry, false);
                }
                self.push_text("}", false);
            }
            _ => {
                self.bump_token();
                self.push_text("{", false);
                self.flush_line();
                self.indent += 1;
                loop {
                    self.flush_pending(self.indent);
                    match self.peek_tok() {
                        Some(Token::RBrace) | None => break,
                        Some(Token::Ident(_) | Token::IdentEscaped(_)) => {
                            self.advance();
                            if matches!(self.peek_tok(), Some(Token::Eq)) {
                                self.advance();
                                self.scan_qname();
                            }
                            self.flush_line();
                        }
                        Some(_) => {
                            self.advance();
                            self.flush_line();
                        }
                    }
                }
                self.indent -= 1;
                self.take_if(|token| matches!(token, Token::RBrace));
                self.flush_line();
            }
        }
    }

    /// One on-part: `name` or `name.tail` (tight dots).
    pub(crate) fn scan_cmmn_on_part(&mut self) {
        self.take_name();
        if matches!(self.peek_tok(), Some(Token::Dot)) {
            self.advance();
            self.take_if(|token| matches!(token, Token::Ident(_) | Token::IdentEscaped(_)));
        }
    }

    /// One `role` line of a roles block: the name and the optional
    /// `as <actor>` binding, with its canonical `;`.
    pub(crate) fn scan_cmmn_roles_item(&mut self) {
        self.advance(); // the contextual `role` word
        self.take_name();
        if matches!(self.peek_tok(), Some(Token::As)) {
            self.advance();
            self.take_name();
        }
        self.scan_cmmn_semicolon();
    }

    /// One typed item of a case-file block: the `.mox` attribute production
    /// (`Type[mult]? name;`) — dotted type, normalized tight multiplicity,
    /// then the name.
    pub(crate) fn scan_cmmn_case_file_item(&mut self) {
        self.scan_qname();
        self.scan_multiplicity();
        self.take_name();
        self.scan_cmmn_semicolon();
    }

    /// Junk inside a `.cmmn` body: consumes the front token (progress) and
    /// scans to the next token that could begin a proper member.
    pub(crate) fn scan_cmmn_junk_member(&mut self, _expected: &str) {
        if !matches!(self.peek_tok(), Some(Token::RBrace) | None) {
            self.advance();
            self.scan_junk_until(|token| {
                matches!(
                    token,
                    Token::RBrace | Token::Ident(_) | Token::IdentEscaped(_)
                )
            });
        }
    }

    /// One `emits <Event> ("," <Event>)* ;` clause (CM4): the names with
    /// their commas, then the canonical `;`.
    pub(crate) fn scan_cmmn_emits(&mut self) {
        self.advance(); // the contextual `emits` word
        loop {
            self.take_name();
            if matches!(self.peek_tok(), Some(Token::Comma)) {
                self.advance();
            } else {
                break;
            }
        }
        self.scan_cmmn_semicolon();
    }

    /// Consumes a source `;` silently and emits the canonical one (the
    /// `.evt` field-`;` rule).
    pub(crate) fn scan_cmmn_semicolon(&mut self) {
        if matches!(self.peek_tok(), Some(Token::Other(';'))) {
            self.bump_token();
        }
        self.push_text(";", true);
    }

    // --- top-level declarations ----------------------------------------------

    /// Consumes and emits one `case <name> { ... }` declaration of a
    /// `.cmmn` file. The body keeps its source order (roles block,
    /// case-file block, plan items).
    pub(crate) fn scan_case(&mut self) {
        self.begin_top_decl();
        self.advance();
        self.take_name();
        self.scan_body(BodyKind::CmmnCase);
    }

    /// The `.cmmn` hoist: identical to [`Formatter::hoist_uc_items`], with
    /// the contextual `case` word ranking after the imports.
    pub(crate) fn hoist_cmmn_items(&mut self) {
        fn rank(token: &Token<'_>) -> usize {
            match token {
                Token::Import => 0,
                Token::Ident(text) if *text == cmmn::CASE => 1,
                _ => usize::MAX,
            }
        }

        // The header is the comment run before the first token.
        let header_end = self
            .nodes
            .iter()
            .position(|node| matches!(node, Node::Token(..)))
            .unwrap_or(self.nodes.len());

        let mut items: Vec<(usize, usize, usize)> = Vec::new(); // (rank, start, end)
        let mut depth = 0usize;
        for (index, node) in self.nodes.iter().enumerate().skip(header_end) {
            let (starts_item, rank) = match node {
                Node::Token(token, _) => (depth == 0 && rank(token) != usize::MAX, rank(token)),
                Node::Comment { own_line, .. } => {
                    // A depth-0 own-line comment whose next token is a
                    // top-level declaration begins that declaration's item.
                    let leads_decl = *own_line
                        && depth == 0
                        && self.nodes[index..].iter().find_map(|node| match node {
                            Node::Token(token, _) => Some(rank(token) != usize::MAX),
                            Node::Comment { .. } => None,
                        }) == Some(true);
                    let rank = if leads_decl {
                        self.nodes[index..]
                            .iter()
                            .find_map(|node| match node {
                                Node::Token(token, _) => Some(rank(token)),
                                _ => None,
                            })
                            .unwrap_or(usize::MAX)
                    } else {
                        usize::MAX
                    };
                    (leads_decl, rank)
                }
            };
            if starts_item || items.is_empty() {
                items.push((rank, index, index));
            }
            items.last_mut().unwrap().2 = index + 1;
            if let Node::Token(token, _) = node {
                match token {
                    Token::LBrace => depth += 1,
                    Token::RBrace => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
        }
        items.sort_by_key(|(rank, _, _)| *rank);
        let mut reordered: Vec<Node<'src>> = self.nodes[..header_end].to_vec();
        for (_, start, end) in &items {
            reordered.extend(self.nodes[*start..*end].iter().cloned());
        }
        self.nodes = reordered;
    }

    /// Unrecognized top-level tokens of a `.cmmn` file: emit them on one
    /// line, stopping at the next `import` keyword or the contextual `case`
    /// word (mirrors the parser's file-level recovery).
    pub(crate) fn scan_top_junk_cmmn(&mut self) {
        self.begin_top_decl();
        loop {
            match self.peek_tok() {
                Some(token)
                    if !matches!(token, Token::Import)
                        && !matches!(token, Token::Ident(text) if text == cmmn::CASE) =>
                {
                    self.advance()
                }
                _ => break,
            }
        }
        self.flush_line();
    }
}

/// The words that end a decision body's bare `{ name* }` list in the
/// formatter: the words that can begin the next plan-item body member
/// (the parser's `DECISION_NAME_LIST_STOPS` twin — the two consumers of
/// the `crate::cmmn` word table must agree).
const CMMN_DECISION_LIST_STOPS: &[&str] = &[
    cmmn::PERFORMER,
    cmmn::EXECUTE,
    cmmn::INVOKES,
    cmmn::INPUTS,
    cmmn::OUTPUTS,
    cmmn::ENTRY,
    cmmn::EXIT,
    cmmn::REQUIRED,
    cmmn::REPEATS,
    cmmn::AUTO,
    cmmn::AFTER,
    cmmn::REPEAT,
];
