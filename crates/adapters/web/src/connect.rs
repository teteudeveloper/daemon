use qrcode::{QrCode, render::svg};
use serde::{Deserialize, Serialize};

use crate::{Access, AccessError, address};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invitation {
    pub address: String,
    pub code: String,
}

impl Invitation {
    pub fn new(access: &Access, port: u16) -> Result<Self, AccessError> {
        let host = address::of_this_computer()
            .map_or_else(|| "localhost".to_owned(), |address| address.to_string());
        Ok(Self {
            address: format!("https://{host}:{port}"),
            code: access.invite()?,
        })
    }

    pub fn local_settings(&self) -> String {
        let port: u16 = self
            .address
            .rsplit_once(':')
            .and_then(|(_, port)| port.parse().ok())
            .unwrap_or_default();
        format!(
            "http://localhost:{}/?settings#{}",
            port.saturating_add(1),
            self.code
        )
    }

    pub fn spoken_code(&self) -> String {
        let (start, end) = self.code.split_at(self.code.len() / 2);
        format!("{start}-{end}")
    }

    pub fn page(&self) -> String {
        let link = format!("{}/#{}", self.address, self.code);
        let drawing = QrCode::new(&link).map_or_else(
            |_| String::new(),
            |code| {
                code.render::<svg::Color<'_>>()
                    .min_dimensions(240, 240)
                    .dark_color(svg::Color("#0c1118"))
                    .light_color(svg::Color("#ffffff"))
                    .build()
            },
        );
        let drawing = drawing
            .split_once("?>")
            .map_or(drawing.as_str(), |(_, picture)| picture);
        include_str!("../assets/connect.html")
            .replace("{{qr}}", drawing)
            .replace("{{address}}", &self.address)
            .replace("{{code}}", &self.spoken_code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_has_all_that_is_needed() {
        let invitation = Invitation {
            address: "https://192.168.0.11:8443".to_owned(),
            code: "ABCDEFGH".to_owned(),
        };
        assert_eq!(
            invitation.local_settings(),
            "http://localhost:8444/?settings#ABCDEFGH"
        );
        let page = invitation.page();
        assert!(page.contains("ABCD-EFGH") && page.contains("<svg"));
        assert!(!page.contains("{{") && !page.contains("<?xml"));
    }
}
