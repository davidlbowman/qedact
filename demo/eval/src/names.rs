//! The evaluation's own names and places. They are wide on purpose: common and rare names, names
//! that are also words, names with diacritics, apostrophes, particles and hyphens, from many
//! origins. None of them come from `demo/synth`, so a detector tuned on the leak checker's patients
//! has no head start here. Every combination is invented.

/// A group of names that are given together, and how often its people write the family name first.
pub struct Origin {
    pub name: &'static str,
    pub first: &'static [&'static str],
    pub last: &'static [&'static str],
    /// Out of 100, how often the family name comes first in a full name.
    pub family_first: u64,
    /// Out of 100, how often a person of this origin is drawn.
    pub weight: u64,
}

pub const ORIGINS: &[Origin] = &[
    Origin {
        name: "anglo",
        first: &[
            "Ashley", "Brandon", "Courtney", "Derek", "Ellen", "Frank", "Gail", "Harold", "Irene", "Jason",
            "Kayla", "Lloyd", "Megan", "Nolan", "Owen", "Paige", "Russell", "Shannon", "Trevor", "Vanessa",
            "Wade", "Wendy", "Bradley", "Carol", "Dustin", "Heather", "Kyle", "Lauren", "Mitchell", "Rose",
            "Grace", "Hunter", "Mark", "April", "June", "Hope", "Will", "Bill", "Dawn", "Faith",
            "Tammy", "Clint", "Bethany", "Garrett", "Darlene", "Elijah", "Brooke", "Cody", "Kristen", "Travis",
        ],
        last: &[
            "Thompson", "Hughes", "Barker", "Caldwell", "Dawson", "Ellison", "Fowler", "Gibbs", "Harmon", "Ingram",
            "Jennings", "Keller", "Lambert", "Mercer", "Norris", "Osborne", "Pruitt", "Ramsey", "Shepherd", "Talbot",
            "Underwood", "Vaughn", "Whitaker", "Yates", "O'Donnell", "O'Connor", "McAllister", "MacKenzie", "Brown", "White",
            "Young", "King", "Rich", "Walker", "Baker", "Cook", "Price", "Little", "Stone", "Hatfield",
            "Pennington", "Crowley", "Sutherland", "Blackwood", "Fairbanks", "Holloway", "Kirkland", "Sweeney", "Gentry", "Booker",
        ],
        family_first: 0,
        weight: 24,
    },
    Origin {
        name: "hispanic",
        first: &[
            "Alejandro", "Ximena", "Guadalupe", "Joaquín", "Lucía", "Rodrigo", "Valeria", "Esteban", "Itzel", "Fernando",
            "Camila", "Santiago", "Rocío", "Iván", "Paola", "Héctor", "Yesenia", "Rafael", "Marisela", "Ernesto",
            "Graciela", "Julio", "Dulce", "Armando", "Leticia", "Raúl", "Verónica", "Gerardo", "Yolanda", "Adrián",
            "María José", "Juan Carlos", "José", "Inés", "Maricruz", "Nayeli", "Jesús", "Consuelo", "Mauricio", "Araceli",
        ],
        last: &[
            "García", "Hernández", "López", "Martínez", "Ramírez", "Flores", "Gutiérrez", "Morales", "Ortiz", "Vargas",
            "Castillo", "Jiménez", "Mendoza", "Ruiz", "Alvarado", "Cervantes", "Domínguez", "Espinoza", "Fuentes", "Guerrero",
            "Ibarra", "Lozano", "Maldonado", "Navarro", "Orozco", "Pacheco", "Rosales", "Salazar", "Trujillo", "Valenzuela",
            "Zamora", "de la Cruz", "del Río", "Peña", "Muñoz", "Núñez", "Villaseñor", "Arellano", "Cisneros", "Bustamante",
        ],
        family_first: 0,
        weight: 15,
    },
    Origin {
        name: "south_asian",
        first: &[
            "Aarav", "Ananya", "Vikram", "Deepika", "Rohan", "Kavya", "Arjun", "Lakshmi", "Siddharth", "Meera",
            "Rahul", "Pooja", "Nikhil", "Shreya", "Harpreet", "Gurpreet", "Manpreet", "Imran", "Farah", "Sanjay",
            "Divya", "Karthik", "Nandini", "Venkatesh", "Anjali", "Rajesh", "Sunita", "Abhishek", "Tanvi", "Prakash",
            "Ayesha", "Zubair", "Tahmina", "Chamari", "Ishaan", "Bhavna", "Raghav", "Sneha", "Arnav", "Jyoti",
        ],
        last: &[
            "Sharma", "Patel", "Reddy", "Iyer", "Nair", "Gupta", "Singh", "Kaur", "Chatterjee", "Banerjee",
            "Mukherjee", "Rao", "Desai", "Joshi", "Menon", "Pillai", "Krishnan", "Venkataraman", "Subramanian", "Bhattacharya",
            "Chaudhary", "Malhotra", "Agarwal", "Kapoor", "Siddiqui", "Qureshi", "Rahman", "Hossain", "Perera", "Wickramasinghe",
            "Thapa", "Shrestha", "Gill", "Sandhu", "Dhillon", "Trivedi", "Kulkarni", "Naidu", "Choudhury", "Bose",
        ],
        family_first: 0,
        weight: 12,
    },
    Origin {
        name: "chinese",
        first: &[
            "Wei", "Jing", "Xiaoming", "Mei", "Jun", "Hao", "Li Na", "Yan", "Zhiwei", "Xin",
            "Xiulan", "Guang", "Lan", "Zihan", "Yuxuan", "Haoran",
        ],
        last: &[
            "Wang", "Li", "Zhang", "Liu", "Chen", "Yang", "Huang", "Zhao", "Wu", "Zhou",
            "Xu", "Sun", "Ma", "Zhu", "Hu", "Guo", "Lin", "He", "Gao", "Luo",
        ],
        family_first: 35,
        weight: 4,
    },
    Origin {
        name: "japanese",
        first: &["Hiroshi", "Haruka", "Kenji", "Aiko", "Takumi", "Sakura", "Ren", "Yuto", "Mio", "Daiki", "Shiori", "Sota", "Hina", "Kaito"],
        last: &[
            "Sato", "Suzuki", "Takahashi", "Watanabe", "Ito", "Yamamoto", "Kobayashi", "Matsumoto", "Inoue", "Ishikawa",
            "Kimura", "Hayashi", "Saito", "Shimizu",
        ],
        family_first: 30,
        weight: 3,
    },
    Origin {
        name: "korean",
        first: &["Minjun", "Seoyeon", "Jiho", "Hyunwoo", "Eunji", "Jisoo", "Jae-won", "Soo-ah", "Dong-hyun", "Ha-eun", "Yejin", "Seojun"],
        last: &["Kim", "Lee", "Park", "Choi", "Jung", "Kang", "Cho", "Yoon", "Jang", "Lim", "Han", "Shin"],
        family_first: 35,
        weight: 3,
    },
    Origin {
        name: "vietnamese",
        first: &["Thanh", "Minh", "Linh", "Duc", "Huong", "Quang", "Bao", "Tuan", "Phuong", "Anh", "Hieu", "Trang"],
        last: &["Nguyen", "Tran", "Le", "Pham", "Hoang", "Vu", "Dang", "Bui", "Do", "Ngo", "Nguyen-Tran", "Huynh"],
        family_first: 40,
        weight: 3,
    },
    Origin {
        name: "arabic",
        first: &[
            "Mohammed", "Ahmad", "Fatima", "Omar", "Layla", "Youssef", "Mariam", "Khalid", "Noor", "Hassan",
            "Aisha", "Ibrahim", "Zainab", "Tariq", "Rania", "Samir", "Huda", "Bilal", "Salma", "Karim",
            "Yasmin", "Faisal", "Amira", "Mustafa", "Dalia", "Hamza", "Leen", "Walid", "Reem", "Jamal",
        ],
        last: &[
            "Al-Farsi", "Al-Rashid", "Khoury", "Nasser", "Saleh", "Mansour", "Abdullah", "El-Amin", "Hamdan", "Darwish",
            "Barakat", "Shalabi", "Aziz", "Qasim", "Al-Masri", "Bakr", "Najjar", "Sabbagh", "Ghanem", "Zaher",
            "Othman", "Suleiman", "Halabi", "Mahmoud", "Hijazi", "Ayoub", "Jaber", "Tamimi", "Abboud", "El-Sayed",
        ],
        family_first: 0,
        weight: 10,
    },
    Origin {
        name: "african",
        first: &[
            "Chidi", "Ngozi", "Adaeze", "Babajide", "Folake", "Tunde", "Yetunde", "Kofi", "Akosua", "Ama",
            "Yaw", "Abena", "Wanjiru", "Kamau", "Achieng", "Otieno", "Thandiwe", "Sipho", "Lindiwe", "Bongani",
            "Zanele", "Tendai", "Chipo", "Tafadzwa", "Mamadou", "Aminata", "Fatoumata", "Ousmane", "Abebe", "Tsion",
            "Selam", "Dawit", "Nnamdi", "Ifeoma",
        ],
        last: &[
            "Okonkwo", "Adeyemi", "Nwosu", "Eze", "Obi", "Balogun", "Adebayo", "Okeke", "Mensah", "Asante",
            "Boateng", "Owusu", "Kariuki", "Njoroge", "Mwangi", "Odhiambo", "Ndlovu", "Dlamini", "Khumalo", "Nkosi",
            "Moyo", "Chikwanha", "Diallo", "Traoré", "Keita", "N'Diaye", "Diop", "Tesfaye", "Bekele", "Haile",
            "Girma", "Oyelowo", "Achebe-Nwankwo", "Uchenna",
        ],
        family_first: 0,
        weight: 10,
    },
    Origin {
        name: "slavic",
        first: &[
            "Aleksandr", "Natalia", "Dmitri", "Olga", "Sergei", "Svetlana", "Pavel", "Irina", "Andrzej", "Agnieszka",
            "Łukasz", "Małgorzata", "Katarzyna", "Wojciech", "Jiří", "Petra", "Miroslav", "Zuzana", "Bogdan", "Oksana",
            "Taras", "Yulia", "Milan", "Jelena", "Dragan", "Snežana", "Vesna", "Nikola", "Radek", "Ludmila",
        ],
        last: &[
            "Ivanov", "Smirnov", "Kuznetsova", "Popov", "Volkov", "Sokolova", "Lebedev", "Morozova", "Wiśniewski", "Wójcik",
            "Kamiński", "Lewandowska", "Dąbrowski", "Nowicki", "Svoboda", "Dvořák", "Černý", "Kovačević", "Petrović", "Jovanović",
            "Nikolić", "Marković", "Shevchenko", "Bondarenko", "Kovalenko", "Tkachenko", "Horák", "Král", "Zelenko", "Szymańska",
        ],
        family_first: 0,
        weight: 8,
    },
    Origin {
        name: "other",
        first: &[
            "Giulia", "Lorenzo", "Chiara", "Francesca", "Elif", "Mehmet", "Ayşe", "Emre", "Zeynep", "Shirin",
            "Arash", "Parisa", "Kaveh", "Niamh", "Siobhan", "Ciarán", "Aoife", "Sven", "Astrid", "Bjørn",
            "Sigrid", "Kalani", "Keoni", "Malia", "Tevita", "Yosef", "Noa", "Avi", "Tamar", "Dimitris",
            "Eleni", "Yannick", "Margaux", "Jürgen", "Anneliese", "Þórunn", "Ægir", "Zoë",
        ],
        last: &[
            "Rossi", "Bianchi", "Esposito", "Romano", "Ricci", "Yılmaz", "Kaya", "Demir", "Çelik", "Şahin",
            "Hosseini", "Rahimi", "Tehrani", "Karimi", "Moradi", "O'Sullivan", "Murphy", "Byrne", "Kavanagh", "Johansson",
            "Berg", "Nilsson", "Haugen", "Kealoha", "Kahananui", "Fifita", "Taufa", "Cohen", "Levi", "Mizrahi",
            "Friedman", "Papadopoulos", "Georgiou", "Dubois", "Lefèvre", "Müller", "Schröder", "van der Meer", "de Vries", "Guðmundsdóttir",
        ],
        family_first: 0,
        weight: 8,
    },
];

/// Names written in their own script, with the script's name.
pub const NATIVE: &[(&str, &str)] = &[
    ("Дмитрий Волков", "cyrillic"),
    ("Анна Кузнецова", "cyrillic"),
    ("Игорь Лебедев", "cyrillic"),
    ("Татьяна Морозова", "cyrillic"),
    ("Олена Шевченко", "cyrillic"),
    ("王伟", "chinese"),
    ("李娜", "chinese"),
    ("张敏", "chinese"),
    ("刘洋", "chinese"),
    ("陈静", "chinese"),
    ("杨磊", "chinese"),
    ("佐藤 花子", "japanese"),
    ("鈴木 一郎", "japanese"),
    ("高橋 美咲", "japanese"),
    ("渡辺 健", "japanese"),
    ("김민준", "korean"),
    ("이서연", "korean"),
    ("박지호", "korean"),
    ("최유진", "korean"),
    ("محمد العلي", "arabic"),
    ("ليلى منصور", "arabic"),
    ("عمر خوري", "arabic"),
    ("سارة نجار", "arabic"),
    ("अनीता शर्मा", "devanagari"),
    ("राहुल वर्मा", "devanagari"),
    ("कविता पटेल", "devanagari"),
    ("Ελένη Παπαδοπούλου", "greek"),
    ("Γιώργος Γεωργίου", "greek"),
    ("נועה כהן", "hebrew"),
    ("יוסף לוי", "hebrew"),
    ("สมชาย ใจดี", "thai"),
    ("มาลี สุขใจ", "thai"),
    ("Nguyễn Thị Hương", "vietnamese"),
    ("Trần Văn Đức", "vietnamese"),
    ("Phạm Minh Châu", "vietnamese"),
    ("Þórunn Guðmundsdóttir", "icelandic"),
    ("Ægir Sigurðsson", "icelandic"),
];

/// Cities, their states, and the first three digits of their ZIP codes.
pub const CITIES: &[(&str, &str, u32)] = &[
    ("Tucson", "AZ", 857),
    ("Boise", "ID", 837),
    ("Duluth", "MN", 558),
    ("Albany", "NY", 122),
    ("Knoxville", "TN", 379),
    ("Spokane", "WA", 992),
    ("Savannah", "GA", 314),
    ("Lubbock", "TX", 794),
    ("Fresno", "CA", 937),
    ("Omaha", "NE", 681),
    ("Burlington", "VT", 54),
    ("Wichita", "KS", 672),
    ("Reno", "NV", 895),
    ("Akron", "OH", 443),
    ("Tulsa", "OK", 741),
    ("Provo", "UT", 846),
    ("Hartford", "CT", 61),
    ("Mobile", "AL", 366),
    ("Billings", "MT", 591),
    ("Fargo", "ND", 581),
    ("Anchorage", "AK", 995),
    ("Honolulu", "HI", 968),
    ("El Paso", "TX", 799),
    ("Santa Fe", "NM", 875),
    ("Baton Rouge", "LA", 708),
    ("Des Moines", "IA", 503),
    ("Little Rock", "AR", 722),
    ("Charleston", "WV", 253),
    ("Portland", "ME", 41),
    ("Grand Rapids", "MI", 495),
    ("Asheville", "NC", 288),
    ("Chattanooga", "TN", 374),
    ("Sioux Falls", "SD", 571),
    ("Cheyenne", "WY", 820),
    ("Bend", "OR", 977),
    ("San Antonio", "TX", 782),
    ("Kalamazoo", "MI", 490),
    ("Pueblo", "CO", 810),
    ("Yakima", "WA", 989),
    ("Las Cruces", "NM", 880),
    ("St. Petersburg", "FL", 337),
    ("Winston-Salem", "NC", 271),
    ("Coeur d'Alene", "ID", 838),
    ("Wilkes-Barre", "PA", 187),
    ("O'Fallon", "MO", 633),
    ("Port St. Lucie", "FL", 349),
    ("Hialeah", "FL", 330),
    ("Brownsville", "TX", 785),
    ("Dearborn", "MI", 481),
    ("Flagstaff", "AZ", 860),
];

pub const STATE_NAMES: &[(&str, &str)] = &[
    ("AZ", "Arizona"), ("ID", "Idaho"), ("MN", "Minnesota"), ("NY", "New York"), ("TN", "Tennessee"),
    ("WA", "Washington"), ("GA", "Georgia"), ("TX", "Texas"), ("CA", "California"), ("NE", "Nebraska"),
    ("VT", "Vermont"), ("KS", "Kansas"), ("NV", "Nevada"), ("OH", "Ohio"), ("OK", "Oklahoma"),
    ("UT", "Utah"), ("CT", "Connecticut"), ("AL", "Alabama"), ("MT", "Montana"), ("ND", "North Dakota"),
    ("AK", "Alaska"), ("HI", "Hawaii"), ("NM", "New Mexico"), ("LA", "Louisiana"), ("IA", "Iowa"),
    ("AR", "Arkansas"), ("WV", "West Virginia"), ("ME", "Maine"), ("MI", "Michigan"), ("NC", "North Carolina"),
    ("SD", "South Dakota"), ("WY", "Wyoming"), ("OR", "Oregon"), ("CO", "Colorado"), ("FL", "Florida"),
    ("PA", "Pennsylvania"), ("MO", "Missouri"),
];

pub const STREET_NAMES: &[&str] = &[
    "Calloway", "Thornbury", "Ridgeview", "Saguaro", "Pinecrest", "Bluebonnet", "Magnolia", "Old Mill", "Quarry",
    "Sycamore Hollow", "Dogwood", "Kestrel", "Bramble", "Heron Bay", "Fox Run", "Copper Canyon", "Prairie Wind",
    "Tamarack", "Lakeshore", "Martin Luther King Jr", "Cesar Chavez", "23rd", "4th", "112th", "Rio Grande",
    "Los Alamos", "Kamehameha", "Bayou Vista", "Cottonwood", "Granite Falls", "Whispering Pines", "Indian Creek",
    "Ponce de Leon", "St. Charles", "Peachtree", "Shady Grove", "Elmhurst", "Hawthorne", "Juniper Ridge", "Mesquite",
];

pub const STREET_SUFFIXES: &[&str] = &[
    "St", "Street", "Ave", "Avenue", "Rd", "Road", "Blvd", "Dr", "Drive", "Ln", "Lane", "Ct", "Way", "Pl", "Ter", "Pkwy",
    "Cir", "Trl", "Hwy",
];

pub const DIRECTIONS: &[&str] = &["N", "S", "E", "W", "NE", "NW", "SE", "SW", "North", "West"];

/// Area codes for phone numbers. The numbers themselves are 555-0100 to 555-0199, which are fictional.
pub const AREA_CODES: &[&str] = &[
    "201", "205", "212", "214", "303", "305", "312", "313", "404", "406", "415", "425", "503", "505", "509", "602",
    "608", "612", "617", "702", "713", "720", "801", "808", "907", "919", "937", "971",
];

/// The parts of email addresses after the `@`: reserved domains only.
pub const EMAIL_DOMAINS: &[&str] = &[
    "example.org", "example.com", "example.net", "mail.example.com", "patients.example.org", "clinic.example.net",
];
