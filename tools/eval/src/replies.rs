use crate::templates::Category;

pub const CATEGORIES: &[Category] = &[
    Category {
        name: "reply_clean",
        weight: 5,
        log_header_percent: 0,
        templates: &[
            "make it punchier", "cut it in half", "sounds good to me", "not quite right", "let me think about it", "call me at noon", "ask me anything",
            "run it again", "do both of them", "undo that last bit", "never mind then", "good point actually", "fair enough", "makes sense now",
            "which one is faster?", "how come?", "say that differently", "rewrite the ending", "drop the last line", "use a friendlier tone", "too formal",
            "less wordy", "love it", "hate it", "hmm not sure", "wait what", "hang on", "back to the first version", "same thing in Python", "port it to Go",
            "add a test for that", "why did it break?", "works for me", "that broke again", "nope, same error", "that fixed it", "awesome work", "cheers mate",
            "see you tomorrow", "talk soon", "good night", "happy Friday", "merry Christmas", "brb", "omg yes", "whatever you think", "your call", "skip it",
            "keep going please", "finish the list", "number two please", "the second option", "option b", "both please", "neither", "in kilograms",
            "round it up", "show your work", "what is the source?", "any alternatives?", "is this legal?", "can I freeze it?", "for two people", "without nuts",
            "vegan version please", "in April maybe", "for my daughter's class", "remind me why", "walk me through it", "start with the basics",
            "assume I know nothing", "be brutally honest", "roast my resume", "pretend you are a pirate", "write a haiku", "tell me a joke", "spell it out",
            "define that term", "sum it up", "tl;dr please", "thoughts?", "ideas?", "really?", "seriously?", "exactly", "precisely", "correct", "wrong",
            "probably", "definitely not", "absolutely", "undecided", "on it", "will do", "roger that", "noted", "understood", "copy that", "deal", "agreed",
            "disagree", "pass", "we sold 120 units", "page 14", "around 30 minutes", "by Tuesday", "at 5pm", "version 2 please",
        ],
    },
    Category {
        name: "reply_name",
        weight: 2,
        log_header_percent: 0,
        templates: &[
            "‹first›",
            "‹name›",
            "‹last›",
            "it's ‹name›",
            "her name is ‹first›",
            "‹first›, my sister",
            "for ‹name› please",
            "no, ‹first› ‹last›",
            "ask ‹first› about it",
            "sorry, I meant ‹last›",
            "it was ‹first›'s idea",
            "with ‹first› and ‹first›",
        ],
    },
];
