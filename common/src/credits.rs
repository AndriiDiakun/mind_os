use crate::i18n::Lang;

pub struct Credit {
    pub name_en: &'static str,
    pub name_uk: &'static str,
    pub role_en: &'static str,
    pub role_uk: &'static str,
}

impl Credit {
    pub fn name(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::En => self.name_en,
            Lang::Uk => self.name_uk,
        }
    }

    pub fn role(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::En => self.role_en,
            Lang::Uk => self.role_uk,
        }
    }
}

pub const THANKS: &[Credit] = &[Credit {
    name_en: "Andrii Diakun",
    name_uk: "Андрій Дякун",
    role_en: "Creator and lead developer",
    role_uk: "засновник і головний розробник",
}];
