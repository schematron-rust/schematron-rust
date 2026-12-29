//! The candidate document being changed, and its XML form.

use schematron_core::schema::Ns;

#[derive(Clone)]
pub(crate) struct Node {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Node>,
    /// Text before the first child.
    pub text: String,
    /// Text in the parent immediately after this element.
    tail: String,
}

impl Node {
    pub(crate) fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            attributes: Vec::new(),
            children: Vec::new(),
            text: String::new(),
            tail: String::new(),
        }
    }

    /// The node at `address`, a list of child indexes from this one. An index
    /// with no child stays where it is.
    pub(crate) fn at_mut(&mut self, address: &[usize]) -> &mut Node {
        address.iter().fold(self, |node, &index| {
            if index < node.children.len() {
                &mut node.children[index]
            } else {
                node
            }
        })
    }

    /// Count the complete subtree, including this element.
    pub(crate) fn element_count(&self) -> usize {
        1 + self.children.iter().map(Self::element_count).sum::<usize>()
    }

    /// Every node's address, this one first.
    pub(crate) fn addresses(&self) -> Vec<Vec<usize>> {
        let mut all = vec![Vec::new()];
        for (index, child) in self.children.iter().enumerate() {
            all.extend(child.addresses().into_iter().map(|mut address| {
                address.insert(0, index);
                address
            }));
        }
        all
    }

    pub(crate) fn set_attribute(&mut self, name: &str, value: String) {
        match self.attributes.iter_mut().find(|(n, _)| n == name) {
            Some(attribute) => attribute.1 = value,
            None => self.attributes.push((name.to_string(), value)),
        }
    }

    /// Gap zero precedes the children. Gap n follows the nth child.
    pub(crate) fn has_text(&self, gap: usize) -> bool {
        match gap {
            0 => !self.text.is_empty(),
            n => !self.children[n - 1].tail.is_empty(),
        }
    }

    pub(crate) fn text_mut(&mut self, gap: usize) -> &mut String {
        if gap == 0 {
            &mut self.text
        } else {
            &mut self.children[gap - 1].tail
        }
    }

    pub(crate) fn remove_child(&mut self, index: usize) {
        // Removing the separator joins the two surrounding text nodes.
        let removed = self.children.remove(index);
        self.text_mut(index).push_str(&removed.tail);
    }

    pub(crate) fn copy_child(&mut self, index: usize) {
        let mut copy = self.children[index].clone();
        // The following text belongs to the parent, outside the copied subtree.
        copy.tail.clear();
        self.children.push(copy);
    }

    pub(crate) fn to_xml(&self, namespaces: &[Ns]) -> String {
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        self.write(&mut out, Some(""), namespaces);
        out
    }

    /// Mixed content disables indentation throughout its subtree because
    /// even whitespace inside a descendant changes the parent's string value.
    fn write(&self, out: &mut String, indent: Option<&str>, namespaces: &[Ns]) {
        let newline = if indent.is_some() { "\n" } else { "" };
        out.push_str(indent.unwrap_or_default());
        out.push('<');
        out.push_str(&self.name);
        for ns in namespaces {
            if ns.prefix != "xml" {
                out.push_str(&format!(
                    " xmlns:{}=\"{}\"",
                    ns.prefix,
                    escape_attribute(&ns.uri)
                ));
            }
        }
        for (name, value) in &self.attributes {
            out.push_str(&format!(" {name}=\"{}\"", escape_attribute(value)));
        }
        if self.children.is_empty() && self.text.is_empty() {
            out.push_str("/>");
            out.push_str(newline);
            return;
        }
        out.push('>');
        if !self.text.is_empty() {
            out.push_str(&escape(&self.text));
        }
        if !self.children.is_empty() {
            let padding = indent.filter(|_| {
                self.text.is_empty() && self.children.iter().all(|child| child.tail.is_empty())
            });
            let child_indent = padding.map(|spaces| format!("{spaces}  "));
            if padding.is_some() {
                out.push('\n');
            }
            for child in &self.children {
                child.write(out, child_indent.as_deref(), &[]);
                if !child.tail.is_empty() {
                    out.push_str(&escape(&child.tail));
                }
            }
            out.push_str(padding.unwrap_or_default());
        }
        out.push_str(&format!("</{}>{newline}", self.name));
    }
}

/// Escapes white space too, which a parser would otherwise turn into spaces.
fn escape_attribute(text: &str) -> String {
    escape(text).replace('\n', "&#10;").replace('\t', "&#9;")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\r', "&#13;")
}

#[test]
fn child_edits_keep_surrounding_text_in_the_parent() {
    let mut p = Node::new("p");
    p.text = "before".into();
    p.children.push(Node::new("a"));
    p.children.push(Node::new("b"));
    *p.text_mut(1) = "between".into();
    *p.text_mut(2) = "after".into();
    p.copy_child(0);
    assert!(p
        .to_xml(&[])
        .contains("<p>before<a/>between<b/>after<a/></p>"));
    p.remove_child(1);
    assert!(p.to_xml(&[]).contains("<p>before<a/>betweenafter<a/></p>"));
    p.remove_child(0);
    assert!(p.to_xml(&[]).contains("<p>beforebetweenafter<a/></p>"));
}

#[test]
fn a_missing_child_keeps_the_current_node() {
    let mut root = Node::new("root");
    root.children.push(Node::new("child"));
    assert_eq!(root.at_mut(&[0, 1]).name, "child");
}
