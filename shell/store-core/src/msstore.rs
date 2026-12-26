//! The answers of the Microsoft Store's own command line, a JSON object to a line.

use serde::Deserialize;
use serde_json::Value;

use crate::model::{App, AppId, Details, Here, Price, Source, Stars};
use crate::shop::Local;

#[derive(Deserialize)]
struct Line {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    data: Value,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Product {
    product_id: Option<String>,
    name: Option<String>,
    publisher_name: Option<String>,
    categories: Option<Vec<String>>,
    logo: Option<String>,
    display_price: Option<String>,
    price: Option<f64>,
    package_family_names: Option<Vec<String>>,
    description: Option<String>,
    notes: Option<String>,
    developer_name: Option<String>,
    screenshots: Option<Vec<String>>,
    product_rating_long_name: Option<String>,
    rating_age: Option<u32>,
    has_trial: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Marks {
    average_rating: Option<f32>,
    star5_count: Option<u32>,
    star4_count: Option<u32>,
    star3_count: Option<u32>,
    star2_count: Option<u32>,
    star1_count: Option<u32>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Whole {
    product_details: Product,
    rating_summary: Option<Marks>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Installed {
    store_id: Option<String>,
    /// The family name of its package.
    package_id: Option<String>,
    display_name: Option<String>,
    publisher: Option<String>,
    version: Option<String>,
    status: Option<String>,
}

/// How the Store's word for "free" begins in the languages it is asked in.
const FREE: [&str; 3] = ["free", "grat", "kosten"];

fn lines(answer: &str) -> impl Iterator<Item = Line> + '_ {
    answer.lines().filter_map(|line| serde_json::from_str(line.trim()).ok())
}

impl Product {
    fn app(&self) -> Option<App> {
        let id = self.product_id.as_deref().filter(|id| !id.is_empty())?;
        let mut app = App::named(AppId::store(id), self.name.as_deref()?.trim());
        app.maker = self.publisher_name.clone().unwrap_or_default().trim().to_string();
        app.kind = self.categories.as_ref().and_then(|all| all.first().cloned()).unwrap_or_default();
        app.logo = self.logo.clone().filter(|url| url.starts_with("https://"));
        app.families = self.package_family_names.clone().unwrap_or_default();
        app.price = match (self.price, self.display_price.as_deref().map(str::trim).unwrap_or_default()) {
            (Some(price), said) if price > 0.0 && !said.is_empty() => Price::Costs(said.to_string()),
            (Some(_), _) | (None, "") => Price::Free,
            // With no number, only its word tells whether it is free or sold by its maker.
            (None, said) if FREE.iter().any(|free| said.to_lowercase().starts_with(free)) => Price::Free,
            (None, _) => Price::Paid,
        };
        Some(app)
    }
}

/// The apps of a list, in its order.
pub fn items(answer: &str) -> Vec<App> {
    lines(answer)
        .filter(|line| line.kind == "item")
        .filter_map(|line| serde_json::from_value::<Product>(line.data).ok()?.app())
        .collect()
}

/// An app and all that its page has.
pub fn one(answer: &str) -> Option<(App, Details)> {
    lines(answer).find_map(|line| {
        let whole = serde_json::from_value::<Whole>(line.data).ok()?;
        let app = whole.product_details.app()?;
        let Product { description, notes, developer_name, screenshots, product_rating_long_name, rating_age, has_trial, .. } =
            whole.product_details;
        let marks = whole.rating_summary.unwrap_or_default();
        let details = Details {
            text: tidy_text(&description.unwrap_or_default()),
            notes: crate::plain_notes(&tidy_text(&notes.unwrap_or_default())),
            age: rating_age.unwrap_or_default(),
            age_said: product_rating_long_name.unwrap_or_default(),
            shots: screenshots.unwrap_or_default().into_iter().filter(|url| url.starts_with("https://")).collect(),
            stars: Stars {
                average: marks.average_rating.unwrap_or_default().clamp(0.0, 5.0),
                each: [marks.star5_count, marks.star4_count, marks.star3_count, marks.star2_count, marks.star1_count]
                    .map(Option::unwrap_or_default),
            },
            trial: has_trial.unwrap_or_default(),
            ..Details::default()
        };
        // The one who made it, where the Store has only who publishes it.
        let maker = developer_name.map(|name| name.trim().to_string()).filter(|name| !name.is_empty());
        let app = App { maker: maker.unwrap_or_else(|| app.maker.clone()), ..app };
        Some((app, details))
    })
}

/// The apps of this PC that came as packages, from the lists of what is installed and of what has
/// something newer. Most are told by their package alone, by which the Store can be asked too.
pub fn installed_here(answer: &str) -> Vec<Local> {
    lines(answer)
        .filter(|line| line.kind == "item")
        .filter_map(|line| {
            let one = serde_json::from_value::<Installed>(line.data).ok()?;
            let family = one.package_id.filter(|id| !id.is_empty());
            let id = one.store_id.filter(|id| !id.is_empty()).map(|id| id.to_uppercase()).or_else(|| family.clone())?;
            let mut app = App::named(AppId { source: Source::Store, id }, one.display_name.as_deref()?.trim());
            app.maker = one.publisher.unwrap_or_default();
            app.families.extend(family);
            let newer = one.status.is_some_and(|status| status.contains("UpdateAvailable")).then(String::new);
            Some(Local { app, here: Here { version: one.version.unwrap_or_default(), newer }, known: true })
        })
        .collect()
}

/// A text with no more than one empty line in a row, and no spaces at the ends of its lines.
pub fn tidy_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut empty = true;
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            if !empty {
                out.push('\n');
            }
            empty = true;
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(line);
            empty = false;
        }
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = concat!(
        r#"{"schemaVersion":1,"command":"search","type":"metadata","data":{"query":"ink"}}"#, "\n",
        r#"{"schemaVersion":1,"command":"search","type":"item","data":{"productId":"9aaa","name":"Ink ","publisherName":"Someone","categories":["Drawing","Other"],"logo":"https://x/y","displayPrice":"Free","price":0,"packageFamilyNames":["Ink_1"]}}"#, "\n",
        "not json\n",
        r#"{"schemaVersion":1,"command":"search","type":"item","data":{"productId":"9BBB","name":"Paint","displayPrice":"$ 9.99","price":9.99,"logo":"http://x"}}"#, "\n",
        r#"{"schemaVersion":1,"command":"search","type":"item","data":{"name":"No id"}}"#, "\n",
        r#"{"schemaVersion":1,"command":"search","type":"completed","data":{}}"#,
    );

    #[test]
    fn a_list_keeps_its_order_and_passes_over_what_it_cannot_read() {
        let apps = items(LIST);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].id, AppId::store("9AAA"));
        assert_eq!((apps[0].name.as_str(), apps[0].kind.as_str()), ("Ink", "Drawing"));
        assert_eq!(apps[0].price, Price::Free);
        assert_eq!(apps[1].price, Price::Costs("$ 9.99".into()));
        assert_eq!(apps[1].logo, None, "only over HTTPS");
    }

    #[test]
    fn a_price_without_a_number_is_free_or_its_makers() {
        let price = |said: &str| {
            let answer = format!(r#"{{"type":"item","data":{{"productId":"9A","name":"Ink","price":null,"displayPrice":"{said}"}}}}"#);
            items(&answer)[0].price.clone()
        };
        assert_eq!(price("Gratuito"), Price::Free);
        assert_eq!(price("Kostenlos"), Price::Free);
        assert_eq!(price(""), Price::Free);
        assert_eq!(price("Pago"), Price::Paid);
    }

    #[test]
    fn a_page_has_its_marks_and_its_text() {
        let answer = r#"{"type":"result","data":{"productDetails":{"productId":"9AAA","name":"Ink","developerName":"The Ink Team","publisherName":"Ink Ltd","description":"One\r\n\r\n\r\n  Two  ","screenshots":["https://a","ftp://b"],"ratingAge":12,"productRatingLongName":"12+","hasTrial":true},"ratingSummary":{"averageRating":4.5,"star5Count":3,"star1Count":1}}}"#;
        let (app, details) = one(answer).expect("a page");
        assert_eq!(app.maker, "The Ink Team");
        assert_eq!(details.text, "One\n\nTwo");
        assert_eq!(details.shots, ["https://a"]);
        assert_eq!((details.stars.average, details.stars.count()), (4.5, 4));
        assert_eq!(details.age, 12);
        assert!(one("").is_none());
        assert!(one(r#"{"type":"error","data":{"message":"no"}}"#).is_none());
    }

    #[test]
    fn what_is_here_is_told_by_its_package() {
        let answer = concat!(
            r#"{"type":"item","data":{"storeId":"9aaa","version":"1.2","displayName":"Ink","status":"Installed"}}"#, "\n",
            r#"{"type":"item","data":{"storeId":null,"packageId":"Pen_1","version":"3","displayName":"Pen ","publisher":"P","status":"StoreUpdateAvailable"}}"#, "\n",
            r#"{"type":"item","data":{"displayName":"Other"}}"#,
        );
        let here = installed_here(answer);
        assert_eq!(here.len(), 2);
        assert_eq!((here[0].app.id.clone(), here[0].here.newer.clone()), (AppId::store("9AAA"), None));
        let pen = &here[1];
        assert_eq!((pen.app.id.id.as_str(), pen.app.name.as_str(), pen.here.version.as_str()), ("Pen_1", "Pen", "3"));
        assert_eq!((pen.app.families.clone(), pen.here.newer.clone()), (vec!["Pen_1".to_string()], Some(String::new())));
    }
}
