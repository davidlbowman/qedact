use crate::recognizer::{Check, Pattern, Prerequisite, Recognizer};

const CHINESE_LEAD_BYTES: &[u8] = &[0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9];
const SURNAME: &str = "(?:欧阳|司马|上官|诸葛|王|李|张|刘|陈|杨|黄|赵|吴|周|徐|孙|马|朱|胡|郭|何|高|林|罗|郑|梁|谢|宋|唐|许|韩|冯|邓|曹|彭|曾|肖|萧|田|董|袁|潘|于|蒋|蔡|余|杜|叶|程|苏|魏|吕|丁|任|沈|姚|卢|姜|崔|钟|谭|陆|汪|范|金|石|廖|贾|夏|韦|付|方|白|邹|孟|熊|秦|邱|江|尹|薛|闫|段|雷|侯|龙|史|陶|黎|贺|顾|毛|郝|龚|邵|万|钱|严|覃|武|戴|莫|孔|向|汤|陳|張|劉|黃|趙|吳|孫|馬|羅|鄭|謝|許|韓|馮|鄧|蕭|葉|蘇|呂|盧|鍾|譚|陸)";
const BEFORE_A_NAME: &str = "(?:患者|病人|病患|姓名[是为為：:]?|客户|家属|联系人|联系|请给|給|给|我叫|名叫|致电)";
const AFTER_A_NAME: &str = "(?:先生|女士|小姐|太太|医生|醫生|护士|主任|大夫|的(?:病历|检查|电话|女儿|儿子|妻子|丈夫|预约|报告))";

pub fn chinese_name() -> Recognizer {
    Recognizer::new(
        "ChineseNameRecognizer",
        "PERSON",
        vec![
            Pattern::new(&format!(r"(?<={BEFORE_A_NAME}){SURNAME}[\u4e00-\u9fff]{{1,2}}"), 0.6, Prerequisite::AnyByte(CHINESE_LEAD_BYTES)),
            Pattern::new(&format!(r"(?<={BEFORE_A_NAME})[\uac00-\ud7a3]{{2,4}}"), 0.6, Prerequisite::AnyByte(CHINESE_LEAD_BYTES)),
            Pattern::new(&format!(r"{SURNAME}[\u4e00-\u9fff]{{0,2}}(?={AFTER_A_NAME})"), 0.6, Prerequisite::AnyByte(CHINESE_LEAD_BYTES)),
        ],
        &[],
        Check::None,
    )
}
