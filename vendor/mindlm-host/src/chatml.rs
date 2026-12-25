pub const IM_START: &str = "<|im_start|>";
pub const IM_END: &str = "<|im_end|>";
pub const TURN_END: &str = "<|im_end|>\n";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    System,
    User,
    Assistant,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

pub fn turn(role: Role, text: &str) -> String {
    let mut out = header(role);
    out.push_str(text);
    out.push_str(IM_END);
    out.push('\n');
    out
}

pub fn header(role: Role) -> String {
    let mut out = String::new();
    out.push_str(IM_START);
    out.push_str(role.name());
    out.push('\n');
    out
}

pub fn continuation(user: &str) -> String {
    let mut out = turn(Role::User, user);
    out.push_str(&header(Role::Assistant));
    out
}

pub fn prompt(system: Option<&str>, user: &str) -> String {
    let mut out = String::new();
    if let Some(system) = system {
        out.push_str(&turn(Role::System, system));
    }
    out.push_str(&continuation(user));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_a_user_turn() {
        assert_eq!(
            prompt(None, "Hi"),
            "<|im_start|>user\nHi<|im_end|>\n<|im_start|>assistant\n"
        );
    }

    #[test]
    fn adds_the_system_turn_first() {
        assert_eq!(
            prompt(Some("Be brief"), "Hi"),
            "<|im_start|>system\nBe brief<|im_end|>\n<|im_start|>user\nHi<|im_end|>\n<|im_start|>assistant\n"
        );
    }

    #[test]
    fn formats_each_role() {
        assert_eq!(
            turn(Role::System, "Rules"),
            "<|im_start|>system\nRules<|im_end|>\n"
        );
        assert_eq!(turn(Role::User, "Hi"), "<|im_start|>user\nHi<|im_end|>\n");
        assert_eq!(
            turn(Role::Assistant, "Hello"),
            "<|im_start|>assistant\nHello<|im_end|>\n"
        );
    }

    #[test]
    fn continues_after_an_answer() {
        assert_eq!(
            continuation("Next"),
            "<|im_start|>user\nNext<|im_end|>\n<|im_start|>assistant\n"
        );
    }

    #[test]
    fn keeps_the_turn_end_in_sync() {
        assert_eq!(TURN_END, format!("{IM_END}\n"));
    }
}
