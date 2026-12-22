use crate::templates::Family;

const HEADER_PERCENT: u64 = 3;

pub const LANGUAGE_FAMILIES: &[Family] = &[
    Family { weight: 6, header_percent: HEADER_PERCENT, templates: SPANISH },
    Family { weight: 5, header_percent: HEADER_PERCENT, templates: FRENCH },
    Family { weight: 6, header_percent: HEADER_PERCENT, templates: GERMAN },
    Family { weight: 6, header_percent: HEADER_PERCENT, templates: PORTUGUESE },
    Family { weight: 7, header_percent: HEADER_PERCENT, templates: VIETNAMESE },
    Family { weight: 8, header_percent: HEADER_PERCENT, templates: TAGALOG },
    Family { weight: 10, header_percent: HEADER_PERCENT, templates: CHINESE },
    Family { weight: 5, header_percent: HEADER_PERCENT, templates: JAPANESE },
    Family { weight: 5, header_percent: HEADER_PERCENT, templates: KOREAN },
    Family { weight: 6, header_percent: HEADER_PERCENT, templates: RUSSIAN },
    Family { weight: 8, header_percent: HEADER_PERCENT, templates: ARABIC },
    Family { weight: 4, header_percent: HEADER_PERCENT, templates: HINDI },
    Family { weight: 4, header_percent: HEADER_PERCENT, templates: TURKISH },
    Family { weight: 3, header_percent: HEADER_PERCENT, templates: DUTCH },
];

const SPANISH: &[&str] = &[
    "Necesito ayuda con ‹person›, su cita del ‹care_date› se canceló y hay que avisar al ‹any_phone›.",
    "Traduce al inglés: \"Me duele la cabeza desde ayer y no puedo dormir\".",
    "Hola, soy ‹person› y quiero cambiar mi dirección a ‹street›, ‹city›.",
    "¿Cuáles son los efectos secundarios más comunes de ‹medication›?",
    "Explícame en palabras sencillas qué significa este resultado del laboratorio.",
    "El expediente ‹record› pertenece a ‹person›, fecha de nacimiento ‹birth_date›.",
    "Haz una lista de preguntas para la próxima reunión del equipo.",
    "Gracias por todo. Mañana seguimos con el informe y luego revisamos los gastos.",
    "Mi mamá se llama ‹person› y vive sola, ¿qué ayudas puede pedir?",
    "Por favor corrige la ortografía de este párrafo y hazlo más corto.",
    "La enfermera ‹family› llamó a ‹given› esta mañana.",
    "Quiero que escribas un correo amable para pedir una prórroga del pago.",
];

const FRENCH: &[&str] = &[
    "Bonjour, je m'appelle ‹person› et je voudrais déplacer ma consultation du ‹care_date›.",
    "Traduis en anglais : « J'ai mal au dos depuis une semaine et je dors mal ».",
    "Quels sont les effets indésirables les plus fréquents de ‹medication› ?",
    "Le dossier ‹record› concerne ‹person›, date de naissance ‹birth_date›.",
    "Explique-moi simplement ce que veut dire ce résultat d'analyse.",
    "Peux-tu corriger l'orthographe de ce paragraphe et le raccourcir ?",
    "Ma mère, ‹person›, habite ‹street› à ‹city› et ne répond plus au ‹any_phone›.",
    "Merci beaucoup, nous reprendrons le rapport demain matin avec toute l'équipe.",
    "L'infirmière ‹family› a parlé avec ‹given› hier soir.",
    "Fais une liste de questions pour la prochaine réunion du service.",
];

const GERMAN: &[&str] = &[
    "Guten Tag, mein Name ist ‹person› und ich möchte meinen Termin am ‹care_date› verschieben.",
    "Übersetze ins Englische: „Ich habe seit gestern Kopfschmerzen und kann nicht schlafen“.",
    "Welche Nebenwirkungen hat ‹medication› am häufigsten?",
    "Die Akte ‹record› gehört zu ‹person›, Geburtsdatum ‹birth_date›.",
    "Erkläre mir bitte in einfachen Worten, was dieser Laborwert bedeutet.",
    "Kannst du diesen Absatz kürzen und die Rechtschreibung prüfen?",
    "Bitte ruf ‹person› unter ‹any_phone› zurück, es geht um die Rechnung.",
    "Meine Mutter ‹person› zieht nach ‹city› und braucht dort einen neuen Hausarzt.",
    "Vielen Dank, wir machen morgen früh mit dem Bericht weiter.",
    "Schreibe mir eine Liste mit Fragen für die nächste Besprechung.",
    "Schwester ‹family› hat gestern Abend mit ‹given› gesprochen.",
    "Wie kann ich den Antrag ausfüllen, wenn die Unterlagen noch fehlen?",
];

const PORTUGUESE: &[&str] = &[
    "Olá, meu nome é ‹person› e preciso remarcar minha consulta do dia ‹care_date›.",
    "Traduza para o inglês: \"Estou com dor de cabeça desde ontem e não consigo dormir\".",
    "Quais são os efeitos colaterais mais comuns de ‹medication›?",
    "O registro ‹record› é de ‹person›, data de nascimento ‹birth_date›.",
    "Você consegue explicar de um jeito simples o que esse exame quer dizer?",
    "Escreva uma mensagem educada pedindo mais prazo para o pagamento.",
    "Minha avó ‹person› mudou para ‹street›, ‹city›, e o telefone novo é ‹any_phone›.",
    "Obrigado, seguimos com o relatório amanhã e depois vemos o resto.",
    "A enfermeira ‹family› falou com ‹given› hoje cedo.",
    "Corrija a ortografia deste parágrafo e deixe o texto dela mais curto, é urgente.",
    "O pedido foi negado porque faltam documentos, o que eu faço agora?",
    "Liste as perguntas que devo fazer na próxima reunião.",
];

const VIETNAMESE: &[&str] = &[
    "Chào bạn, tôi tên là ‹person› và tôi muốn đổi lịch khám ngày ‹care_date›.",
    "Dịch sang tiếng Anh: \"Tôi bị đau đầu từ hôm qua và không ngủ được\".",
    "Tác dụng phụ thường gặp nhất của ‹medication› là gì?",
    "Hồ sơ số ‹record› là của ‹person›, ngày sinh ‹birth_date›.",
    "Hãy giải thích kết quả xét nghiệm này bằng lời đơn giản.",
    "Viết giúp tôi một email lịch sự để xin gia hạn thanh toán.",
    "Mẹ tôi là ‹person›, bà ở ‹street›, ‹city›, số máy ‹any_phone›.",
    "Cảm ơn bạn, ngày mai chúng ta làm tiếp báo cáo nhé.",
    "Sửa lỗi chính tả trong đoạn văn này và viết ngắn lại.",
    "Y tá ‹family› vừa nói chuyện với ‹given› sáng nay.",
    "Gọi lại cho ‹person› khi có kết quả.",
    "Liệt kê những câu hỏi cần hỏi trong buổi họp tới.",
    "Nhắc cả nhóm nộp bài trước thứ sáu.",
];

const TAGALOG: &[&str] = &[
    "Kumusta, ako si ‹person› at gusto kong ilipat ang schedule ko sa ‹care_date›.",
    "Isalin sa Ingles: \"Masakit ang ulo ko mula pa kahapon at hindi ako makatulog\".",
    "Ano ang mga karaniwang side effect ng ‹medication›?",
    "Ang rekord na ‹record› ay kay ‹person›, petsa ng kapanganakan ‹birth_date›.",
    "Ipaliwanag mo naman sa simpleng salita ang resulta ng laboratoryo.",
    "Pakisulat ng magalang na email para humingi ng dagdag na panahon sa bayad.",
    "Ang nanay ko na si ‹person› ay lumipat sa ‹street›, ‹city›, at ito ang numero niya: ‹any_phone›.",
    "Maraming salamat, bukas na natin ituloy ang ulat at ang iba pang gawain.",
    "Pwede bang pakiayos ang baybay ng talatang ito at paikliin mo na rin?",
    "Kinausap ni Nars ‹family› si ‹given› kaninang umaga.",
    "Hindi ko makita ang mga dokumento, saan ko ba dapat hanapin?",
    "Pakitawagan si ‹person› kapag dumating na ang resulta.",
    "Gumawa ka ng listahan ng mga tanong para sa susunod na pulong.",
    "Sabi ng doktor ay uminom ng maraming tubig at magpahinga muna.",
];

const CHINESE: &[&str] = &[
    "您好，我是‹chinese_person›，想把‹care_date›的门诊改期。",
    "把这句话翻译成英文：我从昨天开始头疼，睡不着。",
    "‹medication›最常见的副作用有哪些？",
    "档案编号‹record›属于‹chinese_person›，生日是‹birth_date›。",
    "帮我用简单的话解释一下这个化验结果。",
    "护士‹chinese_family›今天早上联系了‹chinese_person›。",
    "我妈妈‹chinese_person›搬到了‹city›，新号码是‹any_phone›。",
    "谢谢，明天我们继续写报告。",
    "帮‹chinese_person›起草一封邮件，说明费用延期。",
    "会诊医生‹chinese_person›建议复查，‹chinese_person›同意了。",
    "系统提示：用户‹chinese_person›登录失败，请重试",
    "写一份下次会议要问的问题清单。",
    "昨天‹chinese_person›和‹native›都没有来。",
    "這位是‹chinese_person›，請幫忙安排住院。",
    "給‹chinese_person›發送檢驗報告",
    "把这段文字改短一点，并检查错别字。",
    "病房里‹korean_person›正在等‹chinese_family›医生查房。",
    "修改预约时间失败，错误代码‹number›",
];

const JAPANESE: &[&str] = &[
    "‹japanese_person›と申します。‹care_date›の予約を変更したいです。",
    "英語に訳してください：昨日から頭が痛くて眠れません。",
    "‹medication›のよくある副作用は何ですか？",
    "カルテ番号‹record›は‹japanese_person›さんのものです。生年月日は‹birth_date›です。",
    "この検査結果をわかりやすく説明してください。",
    "看護師の‹japanese_family›が今朝‹japanese_person›様に電話しました。",
    "母の‹japanese_person›は‹city›に引っ越しました。番号は‹any_phone›です。",
    "ありがとうございます。明日また報告書の続きをやりましょう。",
    "この段落を短くして、誤字を直してください。",
];

const KOREAN: &[&str] = &[
    "안녕하세요, ‹korean_person›입니다. ‹care_date› 진료를 다른 날로 옮기고 싶어요.",
    "영어로 번역해 줘: 어제부터 머리가 아프고 잠을 못 자요.",
    "‹medication›의 흔한 부작용은 무엇인가요?",
    "차트 번호 ‹record›은 ‹korean_person›님 것이고 생년월일은 ‹birth_date›입니다.",
    "이 검사 결과를 쉬운 말로 설명해 주세요.",
    "간호사가 오늘 아침 ‹korean_person›에게 전화했습니다.",
    "어머니 ‹korean_person›은 ‹city›로 이사했고 번호는 ‹any_phone›입니다.",
    "감사합니다. 내일 보고서를 계속 쓰겠습니다.",
    "이 문단을 짧게 줄이고 맞춤법을 고쳐 주세요.",
];

const RUSSIAN: &[&str] = &[
    "Здравствуйте, меня зовут ‹native›, хочу перенести визит с ‹care_date›.",
    "Переведи на английский: «У меня со вчерашнего дня болит голова, и я не могу уснуть».",
    "Какие побочные эффекты чаще всего бывают у ‹medication›?",
    "Дело ‹record› относится к ‹person›, родился ‹birth_date›.",
    "Объясни простыми словами, что значит этот результат анализа.",
    "Напиши вежливое письмо с просьбой об отсрочке платежа.",
    "Моя мама ‹native› переехала в ‹city›, новый номер ‹any_phone›.",
    "Спасибо, завтра продолжим отчёт, а потом проверим расходы.",
    "Исправь ошибки в этом абзаце и сделай его короче.",
    "Медсестра ‹family› утром говорила с ‹native›.",
    "Составь список вопросов к следующей встрече, почту проверю позже.",
    "Напомни коллегам сдать документы до пятницы.",
];

const ARABIC: &[&str] = &[
    "مرحبا، اسمي ‹native› وأريد تغيير موعدي في ‹care_date›.",
    "ترجم إلى الإنجليزية: «رأسي يؤلمني منذ أمس ولا أستطيع النوم».",
    "ما هي الآثار الجانبية الأكثر شيوعًا لدواء ‹medication›؟",
    "السجل ‹record› يخص ‹native›، مواليد ‹birth_date›.",
    "اشرح لي نتيجة هذا التحليل بكلمات بسيطة.",
    "اكتب رسالة مهذبة لطلب تأجيل الدفع.",
    "والدتي ‹native› انتقلت إلى ‹city› ورقمها الجديد ‹any_phone›.",
    "شكرًا جزيلًا، سنكمل التقرير غدًا ثم نراجع المصاريف.",
    "صحح الأخطاء الإملائية في هذه الفقرة واجعلها أقصر.",
    "تحدثت الممرضة مع ‹native› هذا الصباح.",
    "أرسل الملف إلى ‹person› وعنوانه ‹street› وهاتفه ‹any_phone›.",
    "بريد الشركة لا يعمل والهاتف مغلق، ماذا أفعل؟",
    "ذكّر الفريق بتسليم الأوراق قبل يوم الجمعة.",
    "يعيش جدي وحده ويحتاج إلى رعاية يومية.",
];

const HINDI: &[&str] = &[
    "नमस्ते, मेरा नाम ‹native› है और मुझे ‹care_date› की मुलाक़ात बदलनी है।",
    "अंग्रेज़ी में अनुवाद करो: मुझे कल से सिरदर्द है और नींद नहीं आ रही।",
    "‹medication› के आम दुष्प्रभाव क्या हैं?",
    "फ़ाइल ‹record› ‹native› की है, जन्म तिथि ‹birth_date›।",
    "इस जाँच के नतीजे को आसान शब्दों में समझाओ।",
    "भुगतान के लिए और समय माँगते हुए एक विनम्र ईमेल लिखो।",
    "नर्स ने आज सुबह ‹native› से ‹any_phone› पर बात की।",
    "धन्यवाद, हम कल रिपोर्ट पर काम जारी रखेंगे।",
];

const TURKISH: &[&str] = &[
    "Merhaba, benim adım ‹person› ve ‹care_date› tarihindeki randevumu değiştirmek istiyorum.",
    "İngilizceye çevir: \"Dünden beri başım ağrıyor ve uyuyamıyorum\".",
    "‹medication› ilacının en sık görülen yan etkileri nelerdir?",
    "‹record› numaralı dosya ‹person› adına kayıtlı, doğum tarihi ‹birth_date›.",
    "Bu tahlil sonucunu basit kelimelerle açıklar mısın?",
    "Ödeme için ek süre isteyen kibar bir e-posta yaz.",
    "Annem ‹person› artık ‹city› şehrinde, yeni numarası ‹any_phone›.",
    "Teşekkürler, rapora yarın devam ederiz.",
];

const DUTCH: &[&str] = &[
    "Hallo, ik ben ‹person› en ik wil mijn afspraak van ‹care_date› verzetten.",
    "Vertaal naar het Engels: \"Ik heb sinds gisteren hoofdpijn en kan niet slapen\".",
    "Wat zijn de meest voorkomende bijwerkingen van ‹medication›?",
    "Dossier ‹record› hoort bij ‹person›, geboortedatum ‹birth_date›.",
    "Leg deze uitslag eens uit in gewone woorden.",
    "Schrijf een nette mail waarin ik om uitstel van betaling vraag.",
    "Mijn moeder ‹person› is verhuisd naar ‹street›, ‹city›.",
    "Bedankt, morgen gaan we verder met het verslag.",
];
