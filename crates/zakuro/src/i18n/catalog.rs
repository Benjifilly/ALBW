use super::Lang;

mod de;
mod es;
mod fr;
mod it;
mod ja;
mod ko;
mod nl;
mod pt;
mod ru;
mod zh_hans;
mod zh_hant;

pub fn entries(lang: Lang) -> &'static [(&'static str, &'static str)] {
    match lang {
        Lang::English => &[],
        Lang::French => fr::ENTRIES,
        Lang::Spanish => es::ENTRIES,
        Lang::German => de::ENTRIES,
        Lang::Italian => it::ENTRIES,
        Lang::Portuguese => pt::ENTRIES,
        Lang::Dutch => nl::ENTRIES,
        Lang::Russian => ru::ENTRIES,
        Lang::Japanese => ja::ENTRIES,
        Lang::Korean => ko::ENTRIES,
        Lang::ChineseSimplified => zh_hans::ENTRIES,
        Lang::ChineseTraditional => zh_hant::ENTRIES,
    }
}
