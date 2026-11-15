//! The built-in directory for browsing without a search service
//! (`src/feeds/directory.ts`): well-known, active sources by topic, checked
//! to parse on September 28, 2026. `page` entries are sites without a feed,
//! followed by watching the page for new links.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub topic: &'static str,
    pub title: &'static str,
    pub url: &'static str,
    pub site: &'static str,
    pub description: &'static str,
    pub page: bool,
    pub podcast: bool,
}

/// `directoryTopics`.
pub const TOPICS: [&str; 7] = ["Essays & ideas", "Programming", "AI", "Science", "Design", "News", "Podcasts"];

/// `directory`.
pub const DIRECTORY: &[Entry] = &[
    Entry {
        topic: "Essays & ideas",
        title: "Paul Graham: Essays",
        url: "https://paulgraham.com/articles.html",
        site: "https://paulgraham.com/",
        description: "Essays on startups, programming and how to think. The site has no feed, so its essay list is followed for new links.",
        page: true,
        podcast: false,
    },
    Entry {
        topic: "Essays & ideas",
        title: "Farnam Street",
        url: "https://fs.blog/feed/",
        site: "https://fs.blog/",
        description: "Mental models, decision making and learning.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Essays & ideas",
        title: "Astral Codex Ten",
        url: "https://www.astralcodexten.com/feed",
        site: "https://www.astralcodexten.com/",
        description: "Scott Alexander on psychiatry, science, rationality and culture.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Essays & ideas",
        title: "Marginal Revolution",
        url: "https://marginalrevolution.com/feed",
        site: "https://marginalrevolution.com/",
        description: "Tyler Cowen and Alex Tabarrok on economics and ideas.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Essays & ideas",
        title: "Stratechery",
        url: "https://stratechery.com/feed/",
        site: "https://stratechery.com/",
        description: "Ben Thompson on the strategy and business of technology.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Essays & ideas",
        title: "Derek Sivers",
        url: "https://sive.rs/en.atom",
        site: "https://sive.rs/",
        description: "Short essays on life, work and learning.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Essays & ideas",
        title: "Maggie Appleton",
        url: "https://maggieappleton.com/rss.xml",
        site: "https://maggieappleton.com/",
        description: "Essays and notes on tools for thought, design and AI.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Programming",
        title: "Simon Willison’s Weblog",
        url: "https://simonwillison.net/atom/everything/",
        site: "https://simonwillison.net/",
        description: "Daily notes on LLMs, Python, SQLite and the web.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Programming",
        title: "Julia Evans",
        url: "https://jvns.ca/atom.xml",
        site: "https://jvns.ca/",
        description: "Friendly explanations of systems, networking and tools.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Programming",
        title: "Dan Luu",
        url: "https://danluu.com/atom.xml",
        site: "https://danluu.com/",
        description: "Long-form essays on software, hardware and the industry.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Programming",
        title: "Martin Fowler",
        url: "https://martinfowler.com/feed.atom",
        site: "https://martinfowler.com/",
        description: "Software design, architecture and refactoring.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Programming",
        title: "Hacker News: Front Page",
        url: "https://hnrss.org/frontpage",
        site: "https://news.ycombinator.com/",
        description: "The stories on Hacker News’s front page.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Programming",
        title: "Lobsters",
        url: "https://lobste.rs/rss",
        site: "https://lobste.rs/",
        description: "A computing-focused link aggregator.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Programming",
        title: "Josh W. Comeau",
        url: "https://www.joshwcomeau.com/rss.xml",
        site: "https://www.joshwcomeau.com/",
        description: "Interactive tutorials on CSS, React and animation.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "AI",
        title: "Lil’Log",
        url: "https://lilianweng.github.io/index.xml",
        site: "https://lilianweng.github.io/",
        description: "Lilian Weng’s in-depth surveys of machine learning research.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "AI",
        title: "Import AI",
        url: "https://importai.substack.com/feed",
        site: "https://importai.substack.com/",
        description: "Jack Clark’s weekly newsletter on AI research and policy.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "AI",
        title: "One Useful Thing",
        url: "https://www.oneusefulthing.org/feed",
        site: "https://www.oneusefulthing.org/",
        description: "Ethan Mollick on using AI at work and school.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "AI",
        title: "Interconnects",
        url: "https://www.interconnects.ai/feed",
        site: "https://www.interconnects.ai/",
        description: "Nathan Lambert on language models and open AI research.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "AI",
        title: "Andrej Karpathy",
        url: "https://karpathy.github.io/feed.xml",
        site: "https://karpathy.github.io/",
        description: "Occasional long essays on neural networks.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "AI",
        title: "Hugging Face Blog",
        url: "https://huggingface.co/blog/feed.xml",
        site: "https://huggingface.co/blog",
        description: "Open models, datasets and tools.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Science",
        title: "Quanta Magazine",
        url: "https://www.quantamagazine.org/feed/",
        site: "https://www.quantamagazine.org/",
        description: "Mathematics, physics, biology and computer science, explained.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Science",
        title: "Nature",
        url: "https://www.nature.com/nature.rss",
        site: "https://www.nature.com/",
        description: "News and research from the journal Nature.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Science",
        title: "Shtetl-Optimized",
        url: "https://scottaaronson.blog/?feed=rss2",
        site: "https://scottaaronson.blog/",
        description: "Scott Aaronson on quantum computing and complexity.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Science",
        title: "Ars Technica: Science",
        url: "https://feeds.arstechnica.com/arstechnica/science",
        site: "https://arstechnica.com/science/",
        description: "Science news and features.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Design",
        title: "Smashing Magazine",
        url: "https://www.smashingmagazine.com/feed/",
        site: "https://www.smashingmagazine.com/",
        description: "Web design and front-end development.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Design",
        title: "Nielsen Norman Group",
        url: "https://www.nngroup.com/feed/rss/",
        site: "https://www.nngroup.com/",
        description: "Research-based user experience guidance.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Design",
        title: "A List Apart",
        url: "https://alistapart.com/main/feed/",
        site: "https://alistapart.com/",
        description: "Design, development and meaning of web content.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "News",
        title: "The Verge",
        url: "https://www.theverge.com/rss/index.xml",
        site: "https://www.theverge.com/",
        description: "Technology, science and culture news.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "News",
        title: "Ars Technica",
        url: "https://feeds.arstechnica.com/arstechnica/index",
        site: "https://arstechnica.com/",
        description: "Technology news and analysis.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "News",
        title: "BBC News",
        url: "https://feeds.bbci.co.uk/news/rss.xml",
        site: "https://www.bbc.co.uk/news",
        description: "Top stories from BBC News.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "News",
        title: "NPR News",
        url: "https://feeds.npr.org/1001/rss.xml",
        site: "https://www.npr.org/",
        description: "Top stories from NPR.",
        page: false,
        podcast: false,
    },
    Entry {
        topic: "Podcasts",
        title: "Dwarkesh Podcast",
        url: "https://api.substack.com/feed/podcast/69345.rss",
        site: "https://www.dwarkesh.com/",
        description: "Long interviews with researchers, historians and founders.",
        page: false,
        podcast: true,
    },
    Entry {
        topic: "Podcasts",
        title: "Lex Fridman Podcast",
        url: "https://lexfridman.com/feed/podcast/",
        site: "https://lexfridman.com/",
        description: "Conversations on AI, science, technology and history.",
        page: false,
        podcast: true,
    },
    Entry {
        topic: "Podcasts",
        title: "Acquired",
        url: "https://feeds.transistor.fm/acquired",
        site: "https://www.acquired.fm/",
        description: "The stories behind great companies.",
        page: false,
        podcast: true,
    },
    Entry {
        topic: "Podcasts",
        title: "Hard Fork",
        url: "https://feeds.simplecast.com/l2i9YnTd",
        site: "https://www.nytimes.com/column/hard-fork",
        description: "The New York Times on the future of technology.",
        page: false,
        podcast: true,
    },
    Entry {
        topic: "Podcasts",
        title: "Latent Space",
        url: "https://api.substack.com/feed/podcast/1084089.rss",
        site: "https://www.latent.space/",
        description: "Interviews and news for AI engineers.",
        page: false,
        podcast: true,
    },
    Entry {
        topic: "Podcasts",
        title: "Huberman Lab",
        url: "https://feeds.megaphone.fm/hubermanlab",
        site: "https://www.hubermanlab.com/",
        description: "Neuroscience and practical tools for health.",
        page: false,
        podcast: true,
    },
];

/// `searchDirectory`: entries matching every word of a query, in title,
/// site, topic or description.
pub fn search(query: &str) -> Vec<&'static Entry> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split(crate::js::is_space).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return Vec::new();
    }
    DIRECTORY
        .iter()
        .filter(|entry| {
            let text = format!("{} {} {} {}", entry.title, entry.site, entry.topic, entry.description).to_lowercase();
            words.iter().all(|word| text.contains(word))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_the_built_in_directory() {
        let found: Vec<(&str, bool)> = search("paul graham").iter().map(|e| (e.title, e.page)).collect();
        assert_eq!(found, [("Paul Graham: Essays", true)]);
        assert!(search("podcast ai").iter().any(|e| e.title == "Latent Space"));
        assert!(search("   ").is_empty());
        let mut urls: Vec<&str> = DIRECTORY.iter().map(|e| e.url).collect();
        urls.sort();
        urls.dedup();
        assert_eq!(urls.len(), DIRECTORY.len());
        assert_eq!(DIRECTORY.len(), 37);
        assert!(DIRECTORY.iter().all(|e| TOPICS.contains(&e.topic)));
    }
}
