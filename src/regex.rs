//! The part of Java's regular expressions menu definitions use, matched against a whole text
//! as `Regex.matches` does. Mods may not add a regex crate, so this is a backtracking matcher
//! with a step limit: a pattern that would run away simply does not match.

#[derive(Debug)]
enum Node {
    Char(char),
    Any,
    Set { not: bool, items: Vec<Item> },
    Start,
    End,
    Word { not: bool },
    Group(Vec<Vec<Node>>),
    Look { ahead: bool, not: bool, branches: Vec<Vec<Node>> },
    Repeat { node: Box<Node>, min: u32, max: u32, lazy: bool, possessive: bool },
}

#[derive(Debug)]
enum Item {
    Range(char, char),
    Class(char),
    Nested(bool, Vec<Item>),
}

#[derive(Debug)]
pub struct Regex {
    branches: Vec<Vec<Node>>,
    ignore_case: bool,
}

const STEPS: u32 = 200_000;

impl Regex {
    pub fn new(pattern: &str) -> Option<Regex> {
        let chars: Vec<char> = pattern.chars().collect();
        let mut parser = Parser { chars: &chars, at: 0, ignore_case: false, depth: 0 };
        let branches = parser.branches()?;
        (parser.at == chars.len())
            .then_some(Regex { branches, ignore_case: parser.ignore_case })
    }

    /// Whether the whole of `text` matches.
    pub fn matches(&self, text: &str) -> bool {
        let text: Vec<char> = text.chars().collect();
        let mut run = Run { text: &text, steps: STEPS, ignore_case: self.ignore_case };
        let end = text.len();
        self.branches.iter().any(|branch| run.sequence(branch, 0, &mut |_, at| at == end))
    }
}

struct Parser<'a> {
    chars: &'a [char],
    at: usize,
    ignore_case: bool,
    depth: u32,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek();
        self.at += usize::from(c.is_some());
        c
    }

    fn take(&mut self, text: &str) -> bool {
        let found = text.chars().enumerate().all(|(i, c)| self.chars.get(self.at + i) == Some(&c));
        if found {
            self.at += text.chars().count();
        }
        found
    }

    fn branches(&mut self) -> Option<Vec<Vec<Node>>> {
        self.depth += 1;
        if self.depth > 50 {
            return None;
        }
        let mut branches = vec![Vec::new()];
        while let Some(c) = self.peek() {
            match c {
                ')' => break,
                '|' => {
                    self.at += 1;
                    branches.push(Vec::new());
                }
                _ => {
                    if let Some(node) = self.atom()? {
                        let node = self.repeat(node)?;
                        branches.last_mut()?.push(node);
                    }
                }
            }
        }
        self.depth -= 1;
        Some(branches)
    }

    /// One atom; `Some(None)` is a construct that matches nothing itself, such as `(?i)`.
    #[allow(clippy::option_option)]
    fn atom(&mut self) -> Option<Option<Node>> {
        Some(Some(match self.next()? {
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '[' => {
                let (not, items) = self.set()?;
                Node::Set { not, items }
            }
            '(' => {
                let look = [("?=", true, false), ("?!", true, true), ("?<=", false, false), ("?<!", false, true)];
                if let Some(&(_, ahead, not)) = look.iter().find(|(open, ..)| self.take(open)) {
                    let branches = self.closed()?;
                    return Some(Some(Node::Look { ahead, not, branches }));
                }
                if self.take("?i)") {
                    self.ignore_case = true;
                    return Some(None);
                }
                if !self.take("?:") && self.take("?<") {
                    while self.next()? != '>' {}
                } else if self.peek() == Some('?') {
                    return None;
                }
                Node::Group(self.closed()?)
            }
            '\\' => match self.next()? {
                'b' => Node::Word { not: false },
                'B' => Node::Word { not: true },
                'Q' => {
                    let mut quoted = Vec::new();
                    while self.peek().is_some() && !self.take("\\E") {
                        quoted.push(Node::Char(self.next()?));
                    }
                    Node::Group(vec![quoted])
                }
                c if "dDwWsS".contains(c) => Node::Set { not: false, items: vec![Item::Class(c)] },
                c => Node::Char(self.escape(c)?),
            },
            '*' | '+' | '?' => return None,
            c => Node::Char(c),
        }))
    }

    fn closed(&mut self) -> Option<Vec<Vec<Node>>> {
        let branches = self.branches()?;
        (self.next()? == ')').then_some(branches)
    }

    fn escape(&mut self, c: char) -> Option<char> {
        Some(match c {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'u' => {
                let digits: String = self.chars.get(self.at..self.at + 4)?.iter().collect();
                self.at += 4;
                char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?
            }
            c if c.is_ascii_alphanumeric() => return None,
            c => c,
        })
    }

    fn set(&mut self) -> Option<(bool, Vec<Item>)> {
        self.depth += 1;
        if self.depth > 50 {
            return None;
        }
        let not = self.take("^");
        let mut items = Vec::new();
        loop {
            let c = match self.next()? {
                ']' if !items.is_empty() => break,
                '[' => {
                    let (not, nested) = self.set()?;
                    items.push(Item::Nested(not, nested));
                    continue;
                }
                '\\' => match self.next()? {
                    c if "dDwWsS".contains(c) => {
                        items.push(Item::Class(c));
                        continue;
                    }
                    c => self.escape(c)?,
                },
                c => c,
            };
            let range = self.peek() == Some('-') && self.chars.get(self.at + 1).is_some_and(|c| *c != ']');
            let to = if range {
                self.at += 1;
                match self.next()? {
                    '\\' => {
                        let c = self.next()?;
                        self.escape(c)?
                    }
                    c => c,
                }
            } else {
                c
            };
            items.push(Item::Range(c, to));
        }
        self.depth -= 1;
        Some((not, items))
    }

    fn repeat(&mut self, mut node: Node) -> Option<Node> {
        loop {
            let (min, max) = match self.peek() {
                Some('*') => (0, u32::MAX),
                Some('+') => (1, u32::MAX),
                Some('?') => (0, 1),
                Some('{') => {
                    let close = self.chars[self.at..].iter().position(|c| *c == '}')?;
                    let text: String = self.chars[self.at + 1..self.at + close].iter().collect();
                    self.at += close;
                    match text.split_once(',') {
                        None => {
                            let n = text.parse().ok()?;
                            (n, n)
                        }
                        Some((min, "")) => (min.parse().ok()?, u32::MAX),
                        Some((min, max)) => (min.parse().ok()?, max.parse().ok()?),
                    }
                }
                _ => return Some(node),
            };
            self.at += 1;
            let lazy = self.take("?");
            let possessive = !lazy && self.take("+");
            node = Node::Repeat { node: Box::new(node), min, max, lazy, possessive };
        }
    }
}

struct Run<'a> {
    text: &'a [char],
    steps: u32,
    ignore_case: bool,
}

type Then<'t> = &'t mut dyn FnMut(&mut Run<'_>, usize) -> bool;

impl Run<'_> {
    fn sequence(&mut self, nodes: &[Node], at: usize, then: Then<'_>) -> bool {
        let Some((first, rest)) = nodes.split_first() else {
            return then(self, at);
        };
        self.node(first, at, &mut |run, at| run.sequence(rest, at, then))
    }

    fn node(&mut self, node: &Node, at: usize, then: Then<'_>) -> bool {
        if self.steps == 0 {
            return false;
        }
        self.steps -= 1;
        let here = self.text.get(at).copied();
        match node {
            Node::Char(c) => here.is_some_and(|h| self.same(*c, h)) && then(self, at + 1),
            Node::Any => here.is_some_and(|c| c != '\n' && c != '\r') && then(self, at + 1),
            Node::Set { not, items } => {
                here.is_some_and(|c| self.in_set(items, c) != *not) && then(self, at + 1)
            }
            Node::Start => at == 0 && then(self, at),
            Node::End => at == self.text.len() && then(self, at),
            Node::Word { not } => {
                let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || *c == '_');
                let before = at.checked_sub(1).and_then(|i| self.text.get(i));
                (word(before) != word(self.text.get(at))) != *not && then(self, at)
            }
            Node::Group(branches) => branches.iter().any(|b| self.sequence(b, at, then)),
            Node::Look { ahead, not, branches } => {
                let found = if *ahead {
                    branches.iter().any(|b| self.sequence(b, at, &mut |_, _| true))
                } else {
                    (0..=at).any(|from| {
                        branches.iter().any(|b| self.sequence(b, from, &mut |_, end| end == at))
                    })
                };
                found != *not && then(self, at)
            }
            Node::Repeat { node, min, max, lazy, possessive } => {
                if *possessive {
                    let (mut at, mut count) = (at, 0);
                    while count < *max {
                        let mut end = None;
                        self.node(node, at, &mut |_, to| {
                            end = Some(to);
                            true
                        });
                        match end {
                            Some(to) if to > at => at = to,
                            Some(_) => {
                                count = (*min).max(count);
                                break;
                            }
                            None => break,
                        }
                        count += 1;
                    }
                    return count >= *min && then(self, at);
                }
                self.again(node, (*min, *max), *lazy, 0, at, then)
            }
        }
    }

    fn again(
        &mut self,
        node: &Node,
        (min, max): (u32, u32),
        lazy: bool,
        count: u32,
        at: usize,
        then: Then<'_>,
    ) -> bool {
        // A single character repeats in a loop: titles and lore never nest deep enough to
        // matter, but `.*` over a long text would otherwise recurse once per character.
        if !lazy && matches!(node, Node::Char(_) | Node::Any | Node::Set { .. }) {
            let mut most = 0;
            while most < max && self.node(node, at + most as usize, &mut |_, _| true) {
                most += 1;
            }
            return most >= min
                && (min..=most).rev().any(|n| self.steps > 0 && then(self, at + n as usize));
        }
        if lazy && count >= min && then(self, at) {
            return true;
        }
        if count < max
            && self.node(node, at, &mut |run, to| {
                (to > at || count < min) && run.again(node, (min, max), lazy, count + 1, to, then)
            })
        {
            return true;
        }
        !lazy && count >= min && then(self, at)
    }

    fn same(&self, a: char, b: char) -> bool {
        a == b || (self.ignore_case && a.to_lowercase().eq(b.to_lowercase()))
    }

    fn in_set(&self, items: &[Item], c: char) -> bool {
        items.iter().any(|item| match item {
            Item::Range(from, to) => {
                let within = |c: char| (*from..=*to).contains(&c);
                within(c)
                    || (self.ignore_case
                        && (within(c.to_ascii_lowercase()) || within(c.to_ascii_uppercase())))
            }
            Item::Class(class) => {
                let found = match class.to_ascii_lowercase() {
                    'd' => c.is_ascii_digit(),
                    'w' => c.is_ascii_alphanumeric() || c == '_',
                    _ => matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}'),
                };
                found != class.is_ascii_uppercase()
            }
            Item::Nested(not, items) => self.in_set(items, c) != *not,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(pattern: &str, good: &[&str], bad: &[&str]) {
        let regex = Regex::new(pattern).unwrap_or_else(|| panic!("{pattern} is valid"));
        for text in good {
            assert!(regex.matches(text), "{pattern} matches {text}");
        }
        for text in bad {
            assert!(!regex.matches(text), "{pattern} does not match {text}");
        }
    }

    #[test]
    fn matches_like_java() {
        check(r"\[Lvl \d+\] Tank", &["[Lvl 12] Tank"], &["[Lvl ] Tank", "x[Lvl 1] Tank"]);
        check(r"Bazaar ➜ (Farming|Woods & Fishes|\x22?.+)".replace(r"\x22?", "").as_str(), &["Bazaar ➜ Farming"], &["Bazaar ➜ "]);
        check(r"(?:\(\d+/\d+\) )?Auctions.*", &["(1/2) Auctions", "Auctions: x"], &["(a/2) Auctions"]);
        check(r"(\w+ )*\w+", &["a bc d"], &["a  b", ""]);
        check(r"[^a-c\]]{2,3}", &["xy", "xyz"], &["x", "xa", "wxyz", "x]"]);
        check(r"a.*?b+$", &["ab", "axxbb"], &["axx", "a\nb"]);
        check(r"(?i)hello", &["HeLLo"], &["hallo"]);
        check(r"(?!Foo).*", &["Bar"], &["Foo", "Food"]);
        check(r".*(?<!X)", &["ab"], &["aX"]);
        check(r"\Qa.b\E?", &["a.b", ""], &["axb"]);
        check(r"(?<name>x|)y", &["xy", "y"], &["xx"]);
        check(r"(a*)*b", &["aaab", "b"], &["aaa"]);
        check(r"\d++5", &[], &["1235"]);
    }

    #[test]
    fn refuses_broken_patterns_and_gives_up_on_runaways() {
        for bad in ["(", "[a", "*", "a{x}", "(?>a)", r"\p{L}"] {
            assert!(Regex::new(bad).is_none(), "{bad}");
        }
        check(r"(x+x+)+y", &[], &["xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"]);
    }
}
