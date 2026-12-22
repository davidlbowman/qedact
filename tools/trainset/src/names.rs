pub struct LatinOrigin {
    pub given: &'static [&'static str],
    pub family: &'static [&'static str],
    pub family_name_first_percent: u64,
    pub weight: usize,
}

pub struct NativeScript {
    pub name: &'static str,
    pub given: &'static [&'static str],
    pub family: &'static [&'static str],
    pub family_name_first: bool,
    pub separator: &'static str,
}

pub const LATIN_ORIGINS: &[LatinOrigin] = &[
    LatinOrigin {
        given: &[
            "Abigail", "Aaron", "Beverly", "Calvin", "Clara", "Dean", "Doris", "Edwin", "Eleanor", "Floyd", "Gloria", "Gordon", "Hazel", "Howard",
            "Ivy", "Jerome", "Joanne", "Keith", "Lillian", "Marvin", "Maureen", "Neil", "Norma", "Oliver", "Penelope", "Quentin", "Ralph",
            "Rosalind", "Stanley", "Sylvia", "Theodore", "Ursula", "Vernon", "Violet", "Walter", "Winifred", "Agnes", "Bernard", "Cecil",
            "Delia", "Everett", "Florence", "Gilbert", "Harriet", "Imogen", "Jasper", "Kathleen", "Leonard", "Mabel", "Nigel", "Percy",
            "Rupert", "Stella", "Thelma", "Vivian", "Warren", "Wilma", "Zachary", "Alastair", "Brenda", "Colin", "Desmond", "Edith", "Fiona",
            "Graham", "Hilda", "Ian", "Janet", "Lorraine", "Muriel", "Roland", "Sheila", "Tobias", "Wallace",
        ],
        family: &[
            "Abbott", "Atkinson", "Bancroft", "Barrow", "Bellamy", "Bradshaw", "Calder", "Chambers", "Chandler", "Corbett", "Dalton", "Denholm",
            "Eldridge", "Fairfax", "Fenwick", "Garland", "Goodwin", "Hadley", "Hargrove", "Hawkins", "Hollis", "Huxley", "Jarvis", "Kendall",
            "Kingsley", "Langley", "Lockwood", "Maddox", "Marsh", "Merritt", "Nash", "Oakley", "Pembroke", "Prescott", "Quigley", "Radcliffe",
            "Redmond", "Sinclair", "Stanton", "Thornton", "Truman", "Upton", "Wakefield", "Whitmore", "Winslow", "Wolcott", "Ashworth",
            "Pickering", "Rutherford", "Tennyson", "Hollingsworth", "Smith", "Johnson", "Williams", "Jones", "Davis", "Miller", "Wilson",
            "Moore", "Taylor", "Anderson", "Harris", "Clark", "Lewis", "Robinson", "Hall", "Allen", "Wright", "Scott", "Green", "Adams",
            "Nelson", "Carter", "Roberts", "Turner", "Phillips", "Campbell", "Parker", "Evans", "Edwards", "Collins", "Stewart", "Morris",
            "Rogers", "Reed", "Cooper", "Richardson", "Ward", "Peterson", "Bennett", "Barnes", "Henderson", "Coleman", "Jenkins", "Perry",
            "Powell", "Patterson", "Butler", "Simmons", "Foster", "Bryant",
        ],
        family_name_first_percent: 0,
        weight: 1,
    },
    LatinOrigin {
        given: &[
            "Agustín", "Alicia", "Amparo", "Andrés", "Beatriz", "Benjamín", "Carmen", "Cristóbal", "Dolores", "Eduardo", "Elena", "Emilio",
            "Fabiola", "Federico", "Gonzalo", "Gabriela", "Hugo", "Ignacio", "Isabel", "Jacinto", "Javier", "Lorena", "Lourdes", "Manuel",
            "Marcela", "Milagros", "Nicolás", "Octavio", "Pilar", "Ramiro", "Remedios", "Salvador", "Soledad", "Teresa", "Tomás", "Ulises",
            "Vicente", "Wilfredo", "Zulema", "Ana Lucía", "Luis Miguel",
        ],
        family: &[
            "Acosta", "Aguilar", "Benítez", "Cabrera", "Campos", "Cárdenas", "Contreras", "Delgado", "Escobar", "Estrada", "Figueroa",
            "Galindo", "Gallegos", "Herrera", "Iglesias", "Juárez", "Lara", "León", "Luna", "Medina", "Montoya", "Nieto", "Ochoa", "Paredes",
            "Quintero", "Quiroga", "Rivas", "Robles", "Sandoval", "Santana", "Serrano", "Soto", "Tapia", "Urbina", "Vázquez", "Velasco",
            "Villalobos", "Zapata", "Zúñiga", "Bermúdez", "Sánchez Ortega", "de la Fuente",
        ],
        family_name_first_percent: 0,
        weight: 1,
    },
    LatinOrigin {
        given: &[
            "Adwoa", "Afua", "Ayodele", "Babatunde", "Chiamaka", "Chinedu", "Damilola", "Ebere", "Efua", "Emeka", "Femi", "Funmilayo", "Gbenga",
            "Ikechukwu", "Jumoke", "Kwabena", "Kwame", "Kwesi", "Lerato", "Mandla", "Nana", "Nomvula", "Olamide", "Oluwaseun", "Rudo", "Sizwe",
            "Temitope", "Thabo", "Uzoma", "Wairimu", "Zodwa", "Kipchoge", "Njeri", "Wekesa", "Makena", "Amara", "Chiedza", "Kagiso", "Nnenna",
        ],
        family: &[
            "Adebisi", "Afolabi", "Agyeman", "Akande", "Amadi", "Anyanwu", "Asamoah", "Bello", "Chukwu", "Danjuma", "Ekwueme", "Fashola",
            "Gyamfi", "Ige", "Kimani", "Kipkemboi", "Mbeki", "Mokoena", "Mutua", "Ngcobo", "Nkemelu", "Obiora", "Ochieng", "Ogunleye",
            "Okafor", "Onyango", "Osei", "Sithole", "Wambui", "Zulu", "Mahlangu", "Banda", "Phiri", "Chanda", "Mwale", "Tembo", "Oyelaran",
        ],
        family_name_first_percent: 0,
        weight: 1,
    },
    LatinOrigin {
        given: &[
            "Aditya", "Akash", "Amrita", "Anil", "Aparna", "Bharat", "Chetan", "Deepak", "Gauri", "Harsha", "Indira", "Jayant", "Kiran",
            "Lalit", "Madhuri", "Manoj", "Neha", "Nitin", "Pallavi", "Pranav", "Radhika", "Rakesh", "Ritu", "Sameer", "Sanjana", "Shalini",
            "Suresh", "Swati", "Tarun", "Uma", "Varun", "Vidya", "Yash", "Mohan", "Gopal", "Parvati", "Rekha", "Sunil",
        ],
        family: &[
            "Ahluwalia", "Bajwa", "Bhatt", "Chandra", "Chopra", "Dutta", "Ganguly", "Ghosh", "Grewal", "Hegde", "Jain", "Kamath", "Khanna",
            "Mehta", "Mishra", "Nambiar", "Pandey", "Parikh", "Pathak", "Raman", "Saxena", "Sethi", "Shetty", "Sinha", "Srinivasan",
            "Tiwari", "Varma", "Yadav", "Bhandari", "Karki", "Dasgupta", "Mahajan", "Bhattarai",
        ],
        family_name_first_percent: 0,
        weight: 1,
    },
    LatinOrigin {
        given: &[
            "Akira", "Asuka", "Daisuke", "Emiko", "Fumiko", "Haruto", "Hideki", "Kazuki", "Keiko", "Makoto", "Naoko", "Ryota", "Shun", "Tomoko",
            "Yoshiko", "Yui", "Jian", "Liang", "Ming", "Ping", "Qiang", "Rui", "Ting", "Wen", "Xia", "Yong", "Zhen", "Mingyu", "Seung-ho",
            "Ji-woo", "Min-seo", "Hye-jin", "Sung-min", "Tae-yang", "Kaori", "Shota",
        ],
        family: &[
            "Aoki", "Fujita", "Hasegawa", "Ikeda", "Kato", "Maeda", "Mori", "Nakamura", "Nishimura", "Ogawa", "Okada", "Sakamoto", "Tanaka",
            "Ueda", "Yamada", "Yoshida", "Cai", "Deng", "Feng", "Gu", "Jiang", "Lu", "Pan", "Qian", "Song", "Tang", "Xie", "Yuan", "Zeng",
            "Bae", "Hwang", "Jeon", "Kwon", "Moon", "Ryu", "Seo",
        ],
        family_name_first_percent: 35,
        weight: 1,
    },
    LatinOrigin {
        given: &[
            "Anatoly", "Bohdan", "Borislav", "Darya", "Fyodor", "Galina", "Grigory", "Ilya", "Kseniya", "Larisa", "Mikhail", "Nadezhda", "Pyotr",
            "Roman", "Stanislav", "Tatiana", "Valentina", "Vasily", "Yaroslav", "Zofia", "Bartosz", "Dorota", "Grzegorz", "Halina", "Jarosław",
            "Krzysztof", "Marek", "Mirela", "Ondřej", "Radka", "Tomasz", "Vojtěch", "Zdeněk", "Branka", "Goran", "Ivana", "Milica", "Zoran",
        ],
        family: &[
            "Antonov", "Belov", "Bogdanov", "Fedorova", "Gusev", "Kozlov", "Kuzmin", "Medvedev", "Mironova", "Nikitin", "Orlov", "Pavlova",
            "Romanov", "Semenov", "Sorokin", "Titov", "Vinogradov", "Zaitsev", "Zhukov", "Głowacki", "Jankowski", "Kaczmarek", "Kowalczyk",
            "Mazur", "Pawlak", "Sikora", "Zieliński", "Novák", "Procházka", "Kučera", "Veselý", "Horvat", "Babić", "Đorđević", "Ilić",
        ],
        family_name_first_percent: 0,
        weight: 1,
    },
    LatinOrigin {
        given: &[
            "Adnan", "Bashir", "Dina", "Ehsan", "Farid", "Ghada", "Habib", "Hala", "Jamil", "Kareem", "Lina", "Majid", "Nabil", "Nadia", "Rami",
            "Rasha", "Said", "Sami", "Tarek", "Wafa", "Yara", "Ziad", "Mehdi", "Navid", "Roya", "Shahram", "Taraneh", "Arezoo",
        ],
        family: &[
            "Abdallah", "Aboud", "Asfour", "Awad", "Bakri", "Daher", "Fakhoury", "Ghosn", "Haddad", "Hamdi", "Jabbour", "Kassab", "Khalil",
            "Maalouf", "Nassar", "Rizk", "Sarkis", "Shammas", "Touma", "Zein", "Ahmadi", "Bahrami", "Ebrahimi", "Farahani", "Jafari",
            "Mohammadi", "Najafi", "Rostami", "Sadeghi", "Yazdani",
        ],
        family_name_first_percent: 0,
        weight: 1,
    },
    LatinOrigin {
        given: &[
            "Anders", "Annika", "Bertrand", "Brigitte", "Carsten", "Claudia", "Dieter", "Elodie", "Filippo", "Franziska", "Gaspard", "Heike",
            "Jens", "Katrin", "Lars", "Lieselotte", "Matteo", "Mathilde", "Nils", "Ottavio", "Pascal", "Renate", "Sébastien", "Solène",
            "Thierry", "Ulrike", "Volker", "Wiebke", "Yvonne", "Aurélie", "Benedikt", "Cosimo", "Dagny", "Eero", "Freja", "Henrik", "Ilse",
            "Joost", "Kaja", "Lotte", "Maarten", "Pieter", "Ragnhild", "Saskia", "Tiago", "Joana", "Gonçalo", "Burak", "Cem", "Deniz",
            "Ebru", "Gökhan", "Hakan", "Merve", "Ömer", "Selin", "Tuğba", "Sione", "Losa", "Mele", "Tavita",
        ],
        family: &[
            "Albrecht", "Bergström", "Brandt", "Castelli", "Colombo", "Conti", "De Luca", "Dupont", "Eriksson", "Fischer", "Fontaine", "Gallo",
            "Girard", "Hansen", "Hoffmann", "Jansen", "Koch", "Lindqvist", "Lombardi", "Marino", "Mercier", "Moreau", "Neumann", "Nyström",
            "Pedersen", "Rinaldi", "Rousseau", "Schmitt", "Schneider", "Vogel", "Wagner", "Weber", "Zimmermann", "Bakker", "Visser", "Mulder",
            "Jakobsen", "Halvorsen", "Virtanen", "Korhonen", "Oliveira", "Pereira", "Ferreira", "Carvalho", "Sousa", "Aksoy", "Aydın", "Doğan",
            "Erdem", "Güneş", "Koç", "Öztürk", "Polat", "Tekin", "Yıldız", "Tuilagi", "Faleolo", "Vaifale", "Moala",
        ],
        family_name_first_percent: 0,
        weight: 1,
    },
    LatinOrigin {
        given: &[
            "Amber", "Angel", "Art", "Aspen", "Basil", "Blaze", "Bliss", "Buddy", "Candy", "Chance", "Charity", "Chip", "Christian", "Clay",
            "Cliff", "Colt", "Crystal", "Daisy", "Destiny", "Drew", "Duke", "Earl", "Ebony", "Ginger", "Guy", "Harmony", "Heath", "Holly",
            "Honey", "Ivory", "Jack", "Jade", "Jay", "Jewel", "Justice", "Lance", "Lily", "Major", "Max", "May", "Melody", "Mercy", "Misty",
            "Nick", "Olive", "Opal", "Patience", "Pearl", "Pierce", "Poppy", "Prince", "Ray", "Red", "Reed", "Rob", "Rocky", "Rusty", "Sage",
            "Sandy", "Skip", "Sky", "Sonny", "Star", "Sterling", "Sue", "Tad", "Terry", "Trinity", "Wren", "Woody", "Ace", "August",
            "Victor", "Norm", "Gene", "Herb", "Rod", "Dot", "Bud", "Autumn", "Brook", "Dusty", "Sunny", "Buck", "Royal", "Echo", "Ember",
            "Raven", "Robbie", "Jean", "Tawny", "Carmine", "Faye", "Tate", "Case", "Rex", "Bee",
        ],
        family: &[
            "Barber", "Bass", "Bean", "Berry", "Best", "Bird", "Bishop", "Black", "Bond", "Bridges", "Brooks", "Burns", "Bush", "Butcher",
            "Carpenter", "Church", "Close", "Cotton", "Day", "English", "Farmer", "Fields", "Fish", "Flowers", "Ford", "French", "Glass",
            "Gold", "Golden", "Good", "Gray", "Hardy", "Head", "House", "Knight", "Lamb", "Lane", "Law", "Love", "Mills", "Money", "Moody",
            "Noble", "Parks", "Poole", "Pope", "Porter", "Post", "Powers", "Rivers", "Shields", "Short", "Silver", "Singer", "Sparks",
            "Speed", "Steel", "Strong", "Swift", "Temple", "Wall", "Waters", "Weeks", "Wise", "Wolf", "Wood", "Workman", "Free", "Self",
            "Pace", "Pack", "Peak", "Pool", "Rush", "Salmon", "Savage", "Shell", "Sweet", "Tower", "Trout", "Way", "Wild", "Worth", "Batt",
            "Branch", "Cash", "Dollar", "Drinkwater", "Early", "Grimes", "Hart", "Lovelace", "Pike", "Pond", "Pratt", "Read", "Rowe",
            "Sayers", "Tanner", "Weaver",
        ],
        family_name_first_percent: 0,
        weight: 3,
    },
    LatinOrigin {
        given: &[
            "Li", "Yi", "Bin", "Fang", "Lei", "Na", "Ping", "Shan", "Tao", "Xue", "Ying", "Yun", "Zhen", "Chen", "Eun", "Jin", "Ji-woo",
            "Sun-hee", "Tae", "Yuri", "Ken", "Mai", "Nao", "Rei", "Yui", "Cuong", "Dat", "Hai", "Hoa", "Khoa", "Lam", "Long", "Nhi", "Son",
            "Thu", "Tien", "Trinh", "Tu", "Uyen", "Yen",
        ],
        family: &[
            "Bi", "Bo", "Cui", "Dai", "Dong", "Du", "Fu", "Hou", "Jin", "Kuang", "Lai", "Lau", "Leung", "Lo", "Mo", "Ng", "Ou", "Qi", "Qin",
            "Qiu", "Ren", "Shao", "Shen", "Su", "Tan", "Teo", "Tian", "Tong", "Tsai", "Wan", "Wei", "Wong", "Wu", "Xia", "Xiao", "Xue",
            "Yan", "Yao", "Ye", "Yin", "Yip", "Zheng", "Zhong", "Baek", "Cha", "Gil", "Jo", "Joo", "Ma", "Noh", "Pyo", "Won", "Yu", "Chu",
            "Doan", "Kieu", "La", "Luu", "Quach", "Ta", "Thai", "To", "Trinh", "Vuong",
        ],
        family_name_first_percent: 40,
        weight: 2,
    },
    LatinOrigin {
        given: &[
            "Aidan", "Bridget", "Cormac", "Deirdre", "Finn", "Gwen", "Kieran", "Maura", "Nora", "Patrick", "Roisin", "Sean", "Una", "Brigid",
            "Declan", "Eileen", "Fergus", "Oonagh", "Donal", "Colleen",
        ],
        family: &[
            "O'Brien", "O'Neill", "O'Hara", "O'Leary", "O'Malley", "O'Rourke", "O'Keefe", "O'Reilly", "O'Dowd", "O'Grady", "D'Arcy",
            "D'Ambrosio", "D'Cruz", "M'Baye", "McCarthy", "McBride", "McGrath", "McCoy", "McLaughlin", "McDaniel", "MacLeod", "Fitzgerald",
            "St. Clair", "Bennett-Lowe",
        ],
        family_name_first_percent: 0,
        weight: 1,
    },
];

pub const NATIVE_SCRIPTS: &[NativeScript] = &[
    NativeScript {
        name: "thai",
        given: &["สมศักดิ์", "วิไล", "ประเสริฐ", "นภา", "ธนพล", "ศิริพร", "อนุชา", "กมลา", "ชัยวัฒน์", "พิมพ์ชนก", "สุนทร", "รัตนา", "อภิชาติ", "จันทร์เพ็ญ", "ณัฐพล", "ปิยะดา", "วรวุฒิ", "สุดารัตน์"],
        family: &["ศรีสุข", "วงศ์ไทย", "แสงทอง", "บุญมี", "ทองดี", "รุ่งเรือง", "พงษ์ศิริ", "สุวรรณ", "เจริญผล", "กิตติวงศ์", "ประเสริฐศรี", "ศักดิ์ดี", "มีสุข", "อินทรวงศ์"],
        family_name_first: false,
        separator: " ",
    },
    NativeScript {
        name: "arabic",
        given: &["أحمد", "فاطمة", "خالد", "نور", "يوسف", "مريم", "حسن", "زينب", "طارق", "هدى", "سامي", "رنا", "كريم", "سلمى", "إبراهيم", "آمنة"],
        family: &["الحسيني", "القحطاني", "الشمري", "حداد", "الخطيب", "عثمان", "الزعبي", "البدوي", "الجبوري", "الشريف", "عيسى", "الدوسري", "الكبيسي"],
        family_name_first: false,
        separator: " ",
    },
    NativeScript {
        name: "hebrew",
        given: &["אברהם", "רחל", "דוד", "מרים", "שרה", "אורי", "תמר", "יעל", "איתן", "שירה", "עמית", "ליאור", "נדב", "הדס"],
        family: &["אברמוביץ", "פרידמן", "שפירא", "גולדברג", "ביטון", "אזולאי", "דהן", "פרץ", "אוחיון", "רוזנברג", "קליין"],
        family_name_first: false,
        separator: " ",
    },
    NativeScript {
        name: "devanagari",
        given: &["सुनील", "प्रिया", "अमित", "पूजा", "रमेश", "सीमा", "विजय", "नेहा", "अर्जुन", "गीता", "मनोज", "ऋचा", "संजय", "ममता"],
        family: &["गुप्ता", "सिंह", "जोशी", "मिश्रा", "यादव", "चौहान", "कुमार", "अग्रवाल", "देशपांडे", "कुलकर्णी", "त्रिपाठी"],
        family_name_first: false,
        separator: " ",
    },
    NativeScript {
        name: "bengali",
        given: &["সুমন", "রুমা", "তানভীর", "নাসরিন", "অরিন্দম", "মৌমিতা", "শাহীন", "ফারহানা"],
        family: &["চৌধুরী", "বন্দ্যোপাধ্যায়", "হোসেন", "রহমান", "দাস", "সেন", "মজুমদার"],
        family_name_first: false,
        separator: " ",
    },
    NativeScript {
        name: "tamil",
        given: &["முருகன்", "லக்ஷ்மி", "கார்த்திக்", "பிரியா", "செல்வம்", "மீனா", "அருண்", "தேவி"],
        family: &["ராஜேந்திரன்", "சுப்பிரமணியம்", "கிருஷ்ணன்", "நடராஜன்", "வேலு", "சண்முகம்"],
        family_name_first: false,
        separator: " ",
    },
    NativeScript {
        name: "chinese",
        given: &["建国", "秀英", "丽华", "志强", "海燕", "文杰", "晓明", "婷婷", "子涵", "浩然", "雨萱", "俊杰", "欣怡", "宇轩", "梓涵", "嘉怡", "明辉", "春梅"],
        family: &["赵", "孙", "周", "吴", "郑", "冯", "何", "高", "罗", "林", "黄", "徐", "马", "胡", "朱", "郭", "谢", "宋", "唐", "许"],
        family_name_first: true,
        separator: "",
    },
    NativeScript {
        name: "japanese",
        given: &["太郎", "陽子", "大輔", "恵", "翔太", "結衣", "直樹", "由美", "蓮", "さくら", "健太", "愛", "拓海", "美穂"],
        family: &["田中", "伊藤", "山本", "中村", "小林", "加藤", "吉田", "山田", "松本", "井上", "木村", "清水", "山口", "池田", "橋本", "石川"],
        family_name_first: true,
        separator: " ",
    },
    NativeScript {
        name: "korean",
        given: &["도윤", "하은", "시우", "지안", "수아", "예준", "서윤", "건우", "지우", "민서", "은우", "채원", "현우", "다은"],
        family: &["정", "강", "조", "윤", "장", "임", "한", "오", "신", "권", "황", "안", "송", "류", "홍"],
        family_name_first: true,
        separator: "",
    },
    NativeScript {
        name: "cyrillic",
        given: &["Алексей", "Мария", "Сергей", "Екатерина", "Николай", "Ольга", "Владимир", "Наталья", "Андрей", "Юлия", "Павел", "Людмила", "Богдан", "Оксана"],
        family: &["Соколов", "Попова", "Новиков", "Федорова", "Петров", "Васильева", "Смирнова", "Ковальчук", "Зайцев", "Егорова", "Мельник"],
        family_name_first: false,
        separator: " ",
    },
    NativeScript {
        name: "greek",
        given: &["Νικόλαος", "Μαρία", "Κωνσταντίνος", "Αικατερίνη", "Δημήτριος", "Σοφία", "Ιωάννης", "Αναστασία", "Παναγιώτης", "Χριστίνα"],
        family: &["Παπαδάκης", "Νικολάου", "Κωνσταντίνου", "Αντωνίου", "Βασιλείου", "Οικονόμου", "Μαυρίδης", "Καραγιάννης"],
        family_name_first: false,
        separator: " ",
    },
    NativeScript {
        name: "georgian",
        given: &["ნინო", "გიორგი", "თამარ", "ლევან", "ნათია"],
        family: &["ბერიძე", "კაპანაძე", "გელაშვილი", "მაისურაძე"],
        family_name_first: false,
        separator: " ",
    },
    NativeScript {
        name: "armenian",
        given: &["Արամ", "Անի", "Գոռ", "Լուսինե"],
        family: &["Հովհաննիսյան", "Պետրոսյան", "Սարգսյան", "Գրիգորյան"],
        family_name_first: false,
        separator: " ",
    },
    NativeScript {
        name: "amharic",
        given: &["ብርሃን", "መሰረት", "ዮሐንስ", "ትዕግስት"],
        family: &["ገብረ", "ወልደ", "ታደሰ", "አለሙ"],
        family_name_first: false,
        separator: " ",
    },
    NativeScript {
        name: "vietnamese",
        given: &["Thảo", "Tuấn", "Hằng", "Khánh", "Long", "Nam", "Quỳnh", "Sơn", "Thủy", "Vy", "Ngọc Ánh", "Hữu Phước", "Quốc Bảo", "Gia Hân", "Xuân Mai"],
        family: &["Phan", "Võ", "Đặng", "Đỗ", "Hồ", "Dương", "Lý", "Trịnh", "Đinh", "Lương", "Tạ", "Quách", "Vương"],
        family_name_first: true,
        separator: " ",
    },
    NativeScript {
        name: "icelandic",
        given: &["Sigríður", "Guðrún", "Jón", "Ólafur", "Kristín", "Hafdís", "Einar", "Ragnheiður"],
        family: &["Jónsdóttir", "Ólafsson", "Einarsdóttir", "Kristjánsson", "Þorsteinsson", "Ásgeirsdóttir", "Halldórsson"],
        family_name_first: false,
        separator: " ",
    },
];

pub const CITIES: &[&str] = &[
    "Toledo", "Fort Wayne", "Spartanburg", "Topeka", "Lansing", "Allentown", "Tacoma", "Chico", "Bakersfield", "Pensacola", "Macon",
    "Muncie", "Joplin", "Lafayette", "Laredo", "Missoula", "Casper", "Bozeman", "Bangor", "Lagos", "Nairobi", "Accra", "Kraków", "Gdańsk",
    "Brno", "Lyon", "Porto", "Bologna", "Utrecht", "Malmö", "Tampere", "Izmir", "Pune", "Chennai", "Lahore", "Dhaka", "Kathmandu", "Cebu",
    "Osaka", "Busan", "Chengdu", "Hangzhou", "Da Nang", "Medellín", "Guadalajara", "Valparaíso", "Córdoba", "Curitiba", "Fresnillo",
    "Rockford", "Peoria", "Evansville", "Waco", "Abilene", "Yuma", "Ogden", "Eugene", "Salem", "Modesto", "Stockton",
    "Baton Rouge", "Sioux Falls", "Las Cruces", "Santa Fe", "Bowling Green", "Corpus Christi", "Des Moines", "Winston-Salem", "King of Prussia",
    "L'Aquila", "Val-d'Or", "Villeneuve-d'Ascq", "Martha's Vineyard", "Fond du Lac", "Terre Haute", "Eau Claire", "Wilkes-Barre", "Port St. Lucie",
    "Ho Chi Minh City", "St. Cloud", "Overland Park", "Chattanooga", "Duluth", "Kalamazoo", "Shreveport", "Lubbock", "Reno", "Provo", "Flagstaff",
    "Akron", "Dayton", "Erie", "Scranton", "Rochester", "Yonkers", "Worcester", "Hartford", "Dover", "Biloxi", "Mobile", "Tulsa", "Wichita", "Ames",
];

pub const COUNTRIES: &[&str] = &["Ghana", "Kenya", "Nigeria", "Peru", "Chile", "Poland", "Portugal", "Vietnam", "Nepal", "Ethiopia", "Jordan", "Lebanon", "Morocco", "Ukraine", "Colombia"];

pub const ORGANIZATIONS: &[&str] = &[
    "Bluepeak Health Plan", "Meridian Mutual", "Cascade Care Alliance", "Northwind Pharmacy", "Summit Diagnostics", "Harborview Imaging",
    "Lakeside Orthopedics", "Granite State Dental", "Evergreen Hospice", "Silverline Benefits", "Prairie Rural Health", "Coastal Kidney Center",
];
