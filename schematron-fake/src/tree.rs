//! The candidate document being changed, and its XML form.

use schematron_core::schema::Ns;

#[derive(Clone)]
pub(crate) struct Node {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Node>,
    pub text: String,
}

impl Node {
    pub(crate) fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            attributes: Vec::new(),
            children: Vec::new(),
            text: String::new(),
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

    pub(crate) fn to_xml(&self, namespaces: &[Ns]) -> String {
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        self.write(&mut out, 0, namespaces);
        out
    }

    /// Indentation goes only between elements, so no text value gains space.
    fn write(&self, out: &mut String, depth: usize, namespaces: &[Ns]) {
        let indent = "  ".repeat(depth);
        out.push_str(&indent);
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
            out.push_str("/>\n");
            return;
        }
        out.push('>');
        if self.children.is_empty() {
            out.push_str(&escape(&self.text));
        } else {
            out.push('\n');
            for child in &self.children {
                child.write(out, depth + 1, &[]);
            }
            out.push_str(&indent);
        }
        out.push_str(&format!("</{}>\n", self.name));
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
fn a_missing_child_keeps_the_current_node() {
    let mut root = Node::new("root");
    root.children.push(Node::new("child"));
    assert_eq!(root.at_mut(&[0, 1]).name, "child");
}
