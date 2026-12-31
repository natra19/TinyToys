//! A collection as a whole, in memory: what an import makes and an export takes.

use std::fmt;

use super::report::Report;
use crate::model::{Auth, Body, Collection, Environment, FORMAT, Folder, Request, RequestSettings};

/// A value for the local secret store, under a variable name or an Auth key.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret {
    pub name: String,
    pub value: String,
}

/// Never prints the value.
impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Item {
    Folder(Box<FolderItem>),
    Request(Box<Request>),
}

#[derive(Clone, PartialEq, Eq)]
pub struct FolderItem {
    pub folder: Folder,
    /// Values of the folder's secret variables.
    pub secrets: Vec<Secret>,
    /// In the order they are shown.
    pub items: Vec<Item>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct EnvironmentItem {
    pub environment: Environment,
    /// Values of its secret variables.
    pub secrets: Vec<Secret>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Bundle {
    /// `id` is empty after an import: the store makes one.
    pub collection: Collection,
    /// Values of the collection's secret variables.
    pub secrets: Vec<Secret>,
    pub items: Vec<Item>,
    pub environments: Vec<EnvironmentItem>,
    /// Values behind `SecretValue::Stored(name)` of any Auth of the bundle.
    pub auth_secrets: Vec<Secret>,
    pub report: Report,
}

impl fmt::Debug for Bundle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Bundle(..)")
    }
}

impl Bundle {
    pub fn new(name: &str) -> Self {
        Self {
            collection: Collection {
                format: FORMAT,
                id: String::new(),
                name: name.to_owned(),
                order: Vec::new(),
                auth: Auth::Inherit,
                headers: Vec::new(),
                variables: Vec::new(),
            },
            secrets: Vec::new(),
            items: Vec::new(),
            environments: Vec::new(),
            auth_secrets: Vec::new(),
            report: Report::default(),
        }
    }

    /// Every request, depth first, with the names of its folders.
    pub fn requests(&self) -> Vec<(Vec<&FolderItem>, &Request)> {
        fn walk<'a>(
            items: &'a [Item],
            folders: &mut Vec<&'a FolderItem>,
            out: &mut Vec<(Vec<&'a FolderItem>, &'a Request)>,
        ) {
            for item in items {
                match item {
                    Item::Request(request) => out.push((folders.clone(), request)),
                    Item::Folder(folder) => {
                        folders.push(folder);
                        walk(&folder.items, folders, out);
                        folders.pop();
                    }
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.items, &mut Vec::new(), &mut out);
        out
    }
}

/// A new, empty GET request.
pub fn empty_request(name: &str) -> Request {
    Request {
        format: FORMAT,
        name: name.to_owned(),
        method: "GET".to_owned(),
        url: String::new(),
        description: String::new(),
        skip_headers: Vec::new(),
        params: Vec::new(),
        headers: Vec::new(),
        auth: Auth::Inherit,
        body: Body::None,
        settings: RequestSettings::default(),
        captures: Vec::new(),
    }
}

pub(crate) fn folder(name: &str, items: Vec<Item>) -> FolderItem {
    FolderItem {
        folder: Folder {
            format: FORMAT,
            name: name.to_owned(),
            order: Vec::new(),
            auth: Auth::Inherit,
            headers: Vec::new(),
            variables: Vec::new(),
        },
        secrets: Vec::new(),
        items,
    }
}
