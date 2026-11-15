# Sync storage backends: prices, limits and a recommendation for hosted E2EE sync

Researched November 6, 2026. Read against the [product specification](../product-design.md), §9 (Android, personal sync, and attachment availability) and §10 (Ownership and business model). No code was written; this note is for choosing where hosted sync stores its data.

Sources are the providers' own pricing pages, documentation, public price APIs and terms, all read on November 6, 2026. Where a page could not be fetched (403, connection refused, or a page that renders prices with JavaScript) I say so and name what was used instead; secondary sources are labelled as such. AWS prices come from the official [AWS Price List bulk API](https://pricing.us-east-1.amazonaws.com/offers/v1.0/aws/AmazonS3/current/us-east-1/index.json) (published 2026-11-04), Azure from the official [Azure Retail Prices API](https://prices.azure.com/api/retail/prices), Scaleway from its public [product catalogue API](https://api.scaleway.com/product-catalog/v2alpha1/public-catalog/products?product_types=object_storage), Akamai from the public [Linode API](https://api.linode.com/v4/object-storage/types). EUR prices are converted at the ECB reference rate of **1.1224 USD/EUR for November 5, 2026** ([ECB](https://www.ecb.europa.eu/stats/policy_and_exchange_rates/euro_reference_exchange_rates/html/eurofxref-graph-usd.en.html)), rounded to 1.12. "GB" is 10^9 bytes and "TB" 10^12 unless a provider bills in GiB/TiB, which is converted. Prices exclude VAT and sales tax.

## Summary and recommendation

- **Start all-Cloudflare; move bulk attachments off R2 before selling a 1 TB plan.** Per-vault Durable Objects (SQLite) hold the ordered encrypted update log, vault metadata and the live collaboration relay (hibernatable WebSockets); R2 Standard holds compacted snapshots and attachments. Egress is free, presigned URLs work, and one $5/month Workers Paid account covers the base. A full 100 GB user costs about **$1.60/month** in R2, which fits a $4–5 plan.
- **R2 does not fit a ~$10 1 TB plan.** A full 1 TB user costs **$15/month** in R2 Standard ($12 in IA plus retrieval). Consumer 1–2 TB plans sell for $9.99 (iCloud+, Dropbox Plus, Google AI Plus, Ente). For the 1 TB plan put attachments in a ~$7/TB store: **Backblaze B2** ($6.95/TB, 3× free egress, free API calls, US + EU), **Hetzner Object Storage** (≈$7.11/TB + ≈$1.12/TB egress, EU only), or **OVHcloud One Zone** (≈$7.55/TB, free egress). That brings a full 1 TB user to about $7–7.50/month.
- **Hybrid:** Durable Objects for the log and relay, R2 for snapshots and small or hot objects, B2 (or Hetzner if the EU matters) for attachment blobs, all behind one S3-compatible interface with presigned URLs, so the blob store can change without a client update.
- **Avoid for this workload:** hyperscalers (AWS/GCS/Azure: $0.087–0.12/GB egress makes a 1 TB user cost $27–41), Wasabi (90-day minimum and 1 TB account minimum, now $7.99/TB), and stores with minimum object sizes or durations that punish frequent small snapshot rewrites (AWS IA/Glacier IR 128 KB, Hetzner 64 KB, Storj 50 KB plus 30 days).
- **Prices that changed** compared with the assumptions in the brief: B2 is **$6.95/TB** (was $6; API calls became free), Hetzner Object Storage is **€6.49/month** base (was €4.99, from April 1, 2026), Wasabi is **$7.99/TB** (was $6.99, from July 1, 2026). R2 is still $0.015/GB and Durable Objects SQLite storage is still $0.20/GB-month.

Cheapest viable per full user per month (storage plus the egress assumption in §4; excludes the shared base fees, which amortise to nothing at fleet scale):

| Option | 100 GB user | 1 TB user | Notes |
| --- | --- | --- | --- |
| iDrive e2 | $0.60 | $6.00 | 3× free egress; least established; 1 TB account minimum |
| Backblaze B2 | $0.70 | $6.95 | Free API calls; US West/East, EU Central, CA East |
| Hetzner Object Storage | $0.73 | $7.34 | EU only; 64 KB minimum object; €1/TB egress |
| OVHcloud One Zone | $0.76 | $7.55 | Free egress and API; single zone |
| Storj Standard | $0.84 | $8.40 | $7/TB egress; 30-day minimum; 50 KB minimum |
| Cloudflare R2 Standard | $1.50 | $15.00 | Free egress; simplest with Workers/DOs |
| Self-run Garage on 3× Hetzner SX65 | $0.44 | $4.41 | At 100% fill; you run it |

## 1. What the specification requires of storage

From [§9 and §10](../product-design.md):

- **E2EE everything:** notes, conversations, attachments, pending draft state and revision content are encrypted on the device. The server sees ciphertext and operational metadata only, so it cannot merge CRDT updates. It stores an **ordered encrypted update log per document** and **client-uploaded compacted snapshots**; clients merge.
- **Offline-first Android and desktop**, editing offline and syncing later. Devices need: append-to-log, fetch-since-cursor, upload snapshot, prune log below snapshot.
- **Large attachments are online-only until chosen**, so the backend must serve on-demand ranged or whole-object downloads, ideally straight from storage via presigned URLs rather than through an app server.
- **History is required**, so old snapshots and log segments are retained; retention after cancellation is undecided.
- **Future collaboration is online-only through the server**: non-owners edit only while the server, the owner and they are online. That needs a live relay (WebSockets) with ordering per document; a stateful per-document coordinator suits it.

Storage therefore splits into two layers: a small, hot, ordered, transactional layer (log, cursors, metadata, relay) and a large, cold, blob layer (snapshots, attachments).

## 2. Object storage providers

### 2.1 Price table

All figures as published on November 6, 2026. "Pooled" means the allowance is per account (or subscription), not per bucket, which matters because a sync service is one account serving many users.

| Provider | Storage $/GB-mo (≈ $/TB-mo) | Egress | Requests | Free tier | Minimums | Regions |
| --- | --- | --- | --- | --- | --- | --- |
| [Cloudflare R2](https://developers.cloudflare.com/r2/pricing/) Standard | $0.015 ($15) | Free | Class A $4.50/M, Class B $0.36/M; deletes free | 10 GB-mo, 1M A, 10M B per month | None | Jurisdictions `eu`, `us`, `fedramp`; location hints ([data location](https://developers.cloudflare.com/r2/reference/data-location/)) |
| R2 Infrequent Access | $0.010 ($10) | Free; retrieval $0.01/GB | A $9.00/M, B $0.90/M | None | 30 days | Same |
| [Backblaze B2](https://www.backblaze.com/cloud-storage/pricing) | $6.95/TB ($0.00695) | Free up to 3× average monthly stored (account-wide), then $0.01/GB; unlimited to partner CDNs incl. Cloudflare, Fastly, bunny.net | Classes A, B, C free; Class D (event notifications) $0.004/10k after 2,500/day ([transactions](https://www.backblaze.com/cloud-storage/transaction-pricing)) | First 10 GB | No minimum size or duration | US West, US East, EU Central (Amsterdam), CA East (Toronto); fixed per account ([regions](https://www.backblaze.com/docs/cloud-storage-data-regions)) |
| [Hetzner Object Storage](https://www.hetzner.com/storage/object-storage/) | €6.49/month base incl. 1 TB storage + 1 TB egress; then €0.0087/TB-hour (≈€6.35 ≈ $7.11/TB-mo) | Overage €1.00/TB (≈$0.0011/GB); ingress free; pooled per account | Free | None | 64 KB minimum billable object; hourly billing | Falkenstein, Nuremberg, Helsinki only |
| [Wasabi](https://wasabi.com/pricing) PAYG | $7.99/TB ($0.00799) from July 1, 2026 ([notice](https://docs.wasabi.com/docs/may-2026-wasabi-pricing)) | "Free" if monthly egress ≤ active storage; Wasabi "reserve[s] the right to limit or suspend" repeat offenders ([FAQ](https://wasabi.com/pricing/faq)) | Free | Trial only | 1 TB minimum charge per account; 90-day minimum duration | NA, EMEA, APAC |
| [iDrive e2](https://www.idrive.com/s3-storage-e2/pricing) | $6/TB PAYG; $59.50/TB-year annual | Free up to 3× active storage, then $0.01/GB (the page is internally inconsistent: it also says "no additional charges") | Free | 10 GB trial | 1 TB minimum; no minimum duration | Not stated on the pricing page |
| [OVHcloud](https://www.ovhcloud.com/en/public-cloud/prices/) One Zone Standard | $0.0081103/GiB (≈$0.00755/GB, $7.55/TB) | Free (internal and external) | Free | US$200 credit | None (Standard) | Many EU + NA regions ([product page](https://www.ovhcloud.com/en/public-cloud/object-storage/)) |
| OVHcloud Multi-AZ Standard | $0.0157/GiB first 50 TiB (≈$14.63/TB) | Free | Free | — | None | 3-AZ regions |
| OVHcloud Infrequent Access (1-AZ / 3-AZ) | $0.00436 / $0.01035 per GiB | Free; retrieval $0.00436/GiB | Free | — | 30 days | — |
| [Scaleway](https://www.scaleway.com/en/pricing/storage/) One Zone | €0.000011/GB-hour (≈€0.0080 ≈ $0.0090/GB-mo) | €0.01/GB after 75 GB/month free | Not in catalogue | 75 GB egress | — | fr-par, nl-ams, pl-waw, it-mil |
| Scaleway Multi-AZ | €0.000022/GB-hour (≈€0.016 ≈ $0.018/GB-mo) | Same | — | — | — | — |
| [Storj](https://www.storj.io/pricing) Standard | $7/TB | $7/TB | No segment fees on new tiers | 30-day trial | $5/month account minimum; 30-day minimum duration; 50 KB minimum billed object | Global distribution; "Advanced" tier $10/TB in US SOC 2 sites |
| [Tigris](https://www.tigrisdata.com/pricing/) Standard | $0.02 | Free | A $0.005/1k, B $0.0005/1k; notifications $0.01/1k | 5 GB, 10k A, 100k B | None | Global, multi/dual-region options cost more |
| Tigris IA / Archive IR | $0.01 / $0.004 | Free; retrieval $0.01 / $0.03 per GB | Same | — | 30 / 90 days | — |
| [Impossible Cloud](https://www.impossiblecloud.com/pricing) | €7.99/TB (≈$8.95) | Free "under our fair use policy" | Free | 5 TB for 30 days | Reserved capacity partners-only, ≥25 TB | Europe only |
| [Contabo](https://contabo.com/en/object-storage/) | "from €2.49/month"; €2.49 per 250 GB slice ≈ €9.96/TB ≈ $11.16 (slice pricing from Contabo's [blog](https://contabo.com/blog/most-storage-per-euro-vps-comparison/), not the product page) | Free | Free | — | Sold only to existing Contabo customers | EU, US, Asia |
| [Bunny Storage](https://bunny.net/pricing/storage/) Standard (HDD) | $0.01 for one region; +$0.005/GB per extra replica region | "API egress is free"; to Bunny CDN free; CDN $0.005–0.01/GB ([CDN pricing](https://bunny.net/pricing/cdn/)) | Free | — | $1/month minimum | Many; S3 compatibility not stated on the pricing page |
| Akamai/Linode Object Storage | $5/month incl. 250 GB; overage $0.02/GB ([API](https://api.linode.com/v4/object-storage/types)) | Adds 1 TB to the account's global transfer pool; overage $0.005/GB ([network transfer API](https://api.linode.com/v4/network-transfer/prices)) | Free; per-request charges for E3 endpoints possible "no earlier than October 1, 2027" ([techdocs](https://techdocs.akamai.com/cloud-computing/docs/object-storage-pricing)) | — | — | Many |
| Vultr Standard | $18/month incl. 1 TB storage + 1 TB transfer; $18/TB extra ([product page](https://www.vultr.com/products/object-storage/), via search result; vultr.com/pricing returned 403) | $0.01/GB overage | — | — | — | Many |
| [DigitalOcean Spaces](https://docs.digitalocean.com/products/spaces/details/pricing/) | $5/month incl. 250 GiB; $0.02/GiB extra; cold storage $0.007/GiB | 1,024 GiB included, pooled across buckets; $0.01/GiB overage | Not charged | — | Cold: 30 days, 128 KiB minimum | Several |
| AWS S3 Standard (us-east-1) | $0.023 first 50 TB | $0.09/GB first 10 TB ([AWS Data Transfer price list](https://pricing.us-east-1.amazonaws.com/offers/v1.0/aws/AWSDataTransfer/current/us-east-1/index.json)); first 100 GB/month free account-wide ([S3 pricing](https://aws.amazon.com/s3/pricing/)) | PUT/LIST $0.005/1k, GET $0.0004/1k | — | None | Everywhere |
| AWS S3 Standard-IA | $0.0125 | $0.09 + retrieval $0.01/GB | PUT $0.01/1k, GET $0.001/1k | — | 30 days, 128 KB | — |
| AWS S3 Glacier Instant Retrieval | $0.004 | $0.09 + retrieval $0.03/GB | PUT $0.02/1k, GET $0.01/1k | — | 90 days, 128 KB | — |
| [Google Cloud Storage](https://cloud.google.com/storage/pricing) Standard (us-central1) | $0.000027397/GiB-hour ≈ $0.020/GiB | $0.12/GiB first 10 TiB (Premium tier, worldwide excl. Asia/Australia) | Class A $0.005/1k, B $0.0004/1k | 5 GB-mo in US regions | None | Everywhere |
| GCS Nearline / Coldline | ≈$0.010 / ≈$0.004 per GiB | + retrieval $0.01 / $0.02 per GiB | A $0.01 / $0.02 per 1k | — | 30 / 90 days | — |
| [Azure Blob](https://azure.microsoft.com/en-us/pricing/details/storage/blobs/) Hot LRS (East US) | $0.0208 | $0.087/GB after first 100 GB (Microsoft network routing) | Write $0.05/10k, read $0.004/10k | — | None | Everywhere |
| Azure Cool / Cold LRS | $0.0152 / $0.0036 | + retrieval $0.01 / $0.03 per GB | Cool write $0.10/10k; Cold write $0.18/10k | — | 30 / 90 days (early-delete meters) | — |

Not fetched directly: Scaleway's pricing and product pages returned 403 to every fetch, so its prices come from Scaleway's own public catalogue API; the unit is "per GB" without a time unit, and I read the Standard rates as per GB-hour because ×730 matches Scaleway's historical monthly prices (≈€0.0146 Multi-AZ, ≈€0.0075 One Zone). The catalogue's Glacier rate (€0.000082) does not fit that reading, so it is left out. The 75 GB free egress string is from the product page's own text. Tresorit's pricing page renders prices with JavaScript and gave none. Railway's site refused connections (see §3).

### 2.2 Features that matter here

| Provider | S3 API | Presigned URLs | Max object / multipart | Versioning / object lock | Lifecycle | Event notifications |
| --- | --- | --- | --- | --- | --- | --- |
| R2 | Yes, partial ([S3 API](https://developers.cloudflare.com/r2/api/s3/api/)) | GET, HEAD, PUT, DELETE, up to 7 days; no POST policy ([docs](https://developers.cloudflare.com/r2/api/s3/presigned-urls/)) | 4.995 TiB; 5 GiB single PUT; 10,000 parts; **1 write/s per key** ([limits](https://developers.cloudflare.com/r2/platform/limits/)) | **No S3 versioning or object lock**; R2 has its own [bucket locks](https://developers.cloudflare.com/r2/buckets/bucket-locks/) (retention rules) | [Yes](https://developers.cloudflare.com/r2/buckets/object-lifecycles/) | Via Cloudflare Queues ([docs](https://developers.cloudflare.com/r2/buckets/event-notifications/)); Queues $0.40/M ops after 1M ([pricing](https://developers.cloudflare.com/queues/platform/pricing/)) |
| B2 | Yes ([docs](https://www.backblaze.com/docs/cloud-storage-s3-compatible-api)); no object tagging, no IAM roles, no POST presigned uploads | GET and PUT | 10 TB; parts 5 MB–5 GB ([large files](https://www.backblaze.com/docs/cloud-storage-large-files)) | Versioning yes; object lock yes | Yes | Yes (Class D fee) |
| Hetzner | Yes ([supported actions](https://docs.hetzner.com/storage/object-storage/supported-actions)) | Not stated in docs | 5 TB; 5 GB per part; 10,000 parts; 750 req/s per IP per bucket; 10 Gbit/s per bucket; 100 TB and 50M objects per bucket; 100 buckets per account ([overview](https://docs.hetzner.com/storage/object-storage/overview)) | Versioning and object lock yes | Only noncurrent-version expiration | Unclear in docs |
| Akamai | Yes | Yes | 5 TiB; 10,000 parts; 1 PB/bucket on E1–E2 ([limits](https://techdocs.akamai.com/cloud-computing/docs/object-storage-product-limits)) | — | — | — |
| Contabo | Yes | Shareable links | 5 TB; 3M objects; **250 req/s; 10 MB/s default bandwidth** ([product page](https://contabo.com/en/object-storage/)) | Versioning, object lock | — | — |
| Garage (self-hosted) | Yes ([compatibility](https://garagehq.deuxfleurs.fr/documentation/reference-manual/s3-compatibility/)) | Yes | Multipart yes | **No versioning, no object lock** | Expiration and abort-multipart only | No |

AWS, GCS and Azure support every feature above (versioning, object lock, lifecycle, notifications, presigned URLs, 5 TB objects). Wasabi, OVHcloud, Scaleway, Storj, Tigris and iDrive advertise S3 compatibility with presigned URLs and versioning; I did not verify their notification support.

### 2.3 Caveats per provider

- **R2**: 1 concurrent write per second to the same key returns 429 above that, so never rewrite one "latest snapshot" key rapidly; write content-addressed keys instead. R2 IA's 30-day minimum and retrieval fee make it wrong for snapshots that are replaced often.
- **B2**: price rose twice ($5 → $6 in [October 2023](https://backblaze.com/blog/2023-product-announcement), $6 → $6.95 on May 1 per the [announcement](https://backblaze.com/blog/backblaze-pricing-and-product-updates/); the post states no year, but it is the post that introduced the current $6.95 price and free API calls, so it is the 2026 change). The region is fixed per account, so a US and an EU offering need two accounts.
- **Hetzner**: three price notices in 2026; object storage rose 30% from April 1, 2026 for new and existing customers (secondary: [Tom's Hardware](https://www.tomshardware.com/tech-industry/hetzner-to-raise-prices-by-up-to-37-percent-from-april-1)). EU only. On November 6, every Cost-Optimized cloud server was marked "currently unavailable" ([page](https://www.hetzner.com/cloud/cost-optimized/)), a capacity signal.
- **Wasabi**: the 90-day minimum bills deleted data for 90 days, which hits snapshot compaction and cancellations; the egress "free" is a policy with suspension rights, not a price.
- **MinIO** (for self-hosting): the community edition went into maintenance mode in December 2025 and was marked no longer maintained in early 2026 ([README](https://github.com/minio/minio/blob/master/README.md), [issue #21714](https://github.com/minio/minio/issues/21714)). Use Garage, Ceph RGW or SeaweedFS instead.
- **Contabo**: a 10 MB/s default bandwidth and 3M-object cap rule it out as a fleet store.

### 2.4 Self-hosting references

- **Hetzner Storage Box** (SFTP/SMB/WebDAV/rsync/Borg/restic, **not S3**): BX11 1 TB €3.20, BX21 5 TB €10.90, BX31 10 TB €20.80, BX41 20 TB €40.60 per month, unlimited traffic ([page](https://www.hetzner.com/storage/storage-box/)). BX41 is ≈€2.03 ≈ $2.27/TB-month, but it needs an S3 gateway in front and is one location.
- **Hetzner SX65** dedicated storage server: 4× 16 TB SATA + 2× 1 TB NVMe, 64 GB RAM, unlimited traffic on 1 Gbit/s, €84.00/month + €39 setup, FSN1/HEL1 ([page](https://www.hetzner.com/dedicated-rootserver/sx65/)). Three SX65s running Garage with replication factor 3 give 64 TB usable for €252/month ≈ $4.41/TB at full utilisation, plus your on-call time, disk replacement, and a 1 Gbit/s ceiling per node.

## 3. Metadata, edit log and relay layer

| Option | Base | Storage | Requests / compute | Limits that matter per vault |
| --- | --- | --- | --- | --- |
| [Cloudflare Workers Paid](https://developers.cloudflare.com/workers/platform/pricing/) | $5/month account minimum, covers Workers, KV, DOs | — | Workers: 10M requests incl., then $0.30/M; 30M CPU-ms incl., then $0.02/M | — |
| [Durable Objects](https://developers.cloudflare.com/durable-objects/platform/pricing/) (SQLite) | In Workers Paid | **5 GB-mo incl., then $0.20/GB-mo** (billed since January 7, 2026) | Requests 1M incl., then $0.15/M (WebSocket incoming messages count 20:1; outgoing free); duration 400k GB-s incl., then $12.50/M GB-s; rows read 25B incl., then $0.001/M; rows written 50M incl., then $1.00/M | **10 GB per object**; 2 MB row/BLOB; 100 KB SQL statement; ~1,000 req/s soft per object; 32 MiB WebSocket message; unlimited objects ([limits](https://developers.cloudflare.com/durable-objects/platform/limits/)); `eu`/`us`/`fedramp` jurisdictions ([data location](https://developers.cloudflare.com/durable-objects/reference/data-location/)) |
| [D1](https://developers.cloudflare.com/workers/platform/pricing/) | In Workers Paid | 5 GB incl., then **$0.75/GB-mo** | Same row prices as DO SQLite | 10 GB per database; 1M databases (first 100k included); 1 TB per account ([limits](https://developers.cloudflare.com/d1/platform/limits/)) |
| [Neon](https://neon.com/pricing) Launch | No fixed fee | $0.35/GB-mo; instant-restore history $0.20/GB-mo | $0.106/CU-hour; scales to zero after 5 min | 500 GB egress per project, then $0.10/GB; 100 projects |
| [Supabase](https://supabase.com/pricing) Pro | $25/month incl. $10 compute credit | DB disk 8 GB incl., then $0.125/GB; file storage 100 GB incl., then $0.0213/GB | Realtime 5M messages and 500 peak connections incl., then $2.50/M and $10/1,000 | 250 GB egress, then $0.09/GB |
| Railway | Hobby $5, Pro $20/month incl. same usage credit | Volumes $0.15/GB-mo; buckets $0.015/GB-mo with free egress and S3 ops | Egress $0.05/GB | Secondary: from search-result extracts of [railway.com/pricing](https://railway.com/pricing) and [docs](https://docs.railway.com/pricing/plans); the site refused connections from this machine |
| [Turso](https://turso.tech/pricing) | Developer $4.99, Scaler $24.92/month | 9 / 24 GB incl., then $0.75 / $0.50 per GB | Writes $1 / $0.80 per M beyond 25M / 100M | Unlimited databases on paid plans |
| [PlanetScale Postgres](https://planetscale.com/pricing) | PS-5 $5/month single node, $15 HA | Not stated on page (EBS billed separately) | — | 1/16 vCPU, 512 MiB |
| Self-run Postgres on Hetzner Cloud | CX33 €8.99/month (4 vCPU, 8 GB, 80 GB NVMe, 20 TB traffic); overage €1/TB ([page](https://www.hetzner.com/cloud/cost-optimized/)) | Fixed | Fixed | Showed "currently unavailable" on November 6; you run backups, failover and the relay yourself |

Why Durable Objects fit this design:

- **One object per vault (or per shared document) is the natural unit.** It serialises writes, so it assigns log sequence numbers with no extra locking; its SQLite holds the log, cursors and attachment index; the 10 GB cap per object is far above a compacted text log, and older log segments can move to R2 as content-addressed blobs.
- **It is also the relay for future online-only collaboration.** With the [WebSocket Hibernation API](https://developers.cloudflare.com/durable-objects/best-practices/websockets/), clients stay connected while the object is evicted, pings are answered without waking it, and "Billable Duration (GB-s) charges do not accrue during hibernation". Plain `accept()` bills the whole connection time, so the hibernation API is required. Per-connection attachments are capped at 16 KB.
- **Cost per heavy user** (my estimate): 20,000 update batches/month ≈ 20k requests ($0.003) + 20k rows written ($0.02); 0.5 GB of log and metadata ≈ $0.10; duration with hibernation well under $0.05. Worst case without hibernation, 128 MB awake 60 h/month = 27,000 GB-s ≈ $0.34. The included allowances cover most of this at small scale.

D1 costs 3.75× DO SQLite per GB and is a shared database rather than a per-vault actor. Neon, Supabase, Turso and Railway price storage at $0.125–0.75/GB and need a separate WebSocket service; Supabase Realtime is the only bundled relay, and its per-message price ($2.50/M) is higher than DO's ($0.15/M at 20:1, ≈ $0.0075/M messages).

## 4. Cost model

### 4.1 Assumptions

- **Storage**: a "full" user fills the plan, 100 GB or 1 TB; a "typical" user stores 10 GB (I found no published fill-rate data; consumer plans are mostly under-filled, so this is a guess to replace with real data).
- **Egress**: 20% of stored data per month, made of one full re-download per year for a new device (≈8.3%/month) plus on-demand attachment reads (≈11.7%/month). So 20 GB/month for 100 GB, 200 GB for 1 TB, 2 GB for 10 GB.
- **Requests**: about 10k writes and 100k reads per user-month on the blob store, which costs ≤ $0.08 on R2 and nothing on most others; ignored in the table below except where noted.
- **Hot layer**: $0.10/user-month for Durable Objects (from §3) at every tier.
- **Base fees** ($5 Workers Paid, €6.49 Hetzner, $5 DO Spaces, Wasabi and iDrive 1 TB minimums) amortise across the fleet and are ignored per user; allowances (B2 3×, iDrive 3×, Wasabi 1×) are applied per user, which is how they behave at fleet scale.

### 4.2 Blob storage per user-month

| Provider / class | $/TB-mo | 10 GB typical | 100 GB full | 1 TB full |
| --- | --- | --- | --- | --- |
| iDrive e2 | 6.00 | $0.06 | $0.60 | $6.00 |
| Backblaze B2 | 6.95 | $0.07 | $0.70 | $6.95 |
| Hetzner Object Storage | 7.11 | $0.07 | $0.73 | $7.34 |
| OVHcloud One Zone | 7.55 | $0.08 | $0.76 | $7.55 |
| Wasabi | 7.99 | $0.08 | $0.80 | $7.99 |
| Storj Standard | 7.00 | $0.08 | $0.84 | $8.40 |
| Impossible Cloud | 8.95 | $0.09 | $0.89 | $8.95 |
| Bunny Standard, 1 region | 10.00 | $0.10 | $1.00 | $10.00 |
| Contabo | 11.16 | $0.11 | $1.12 | $11.16 |
| Scaleway One Zone | 8.99 | $0.11 | $1.12 | $11.23 |
| Cloudflare R2 IA | 10.00 | $0.12 | $1.20 | $12.00 |
| Tigris IA | 10.00 | $0.12 | $1.20 | $12.00 |
| OVHcloud Multi-AZ | 14.63 | $0.15 | $1.46 | $14.63 |
| **Cloudflare R2 Standard** | 15.00 | $0.15 | $1.50 | $15.00 |
| Vultr Standard | 18.00 | $0.20 | $2.00 | $20.00 |
| Tigris Standard | 20.00 | $0.20 | $2.00 | $20.00 |
| Scaleway Multi-AZ | 17.99 | $0.20 | $2.02 | $20.23 |
| DigitalOcean Spaces | 18.63 | $0.20 | $2.05 | $20.49 |
| Akamai | 20.00 | $0.21 | $2.10 | $21.00 |
| Azure Cold LRS | 3.60 | $0.27 | $2.70 | $27.00 |
| AWS S3 Glacier IR | 4.00 | $0.28 | $2.80 | $28.00 |
| AWS S3 Standard-IA | 12.50 | $0.33 | $3.25 | $32.50 |
| GCS Nearline | 9.31 | $0.34 | $3.35 | $33.53 |
| Azure Hot LRS | 20.80 | $0.38 | $3.82 | $38.20 |
| AWS S3 Standard | 23.00 | $0.41 | $4.10 | $41.00 |
| GCS Standard | 18.63 | $0.41 | $4.10 | $40.98 |
| Self-run Garage, 3× SX65 (full) | 4.41 | $0.04 | $0.44 | $4.41 |
| Hetzner Storage Box BX41 (not S3, full) | 2.27 | $0.02 | $0.23 | $2.27 |

Hyperscaler cold tiers look cheap per TB but egress at $0.087–0.12/GB dominates; the 20% read assumption alone adds $17–24 per full 1 TB user.

### 4.3 Payment processing

Stripe US standard pricing: **2.9% + 30¢** per successful domestic card charge, +1.5% international cards, +1% currency conversion; **Stripe Billing 0.7%** of billing volume (pay-as-you-go); Stripe Tax 0.5% per transaction ([Stripe pricing](https://stripe.com/pricing)). On a $5 monthly charge that is $0.48 (9.6%); on $48 yearly it is $2.03 ($0.17/month). Annual billing roughly triples what is left per dollar on small plans.

### 4.4 Margin at example prices (full users, hot layer $0.10 included, domestic card, no tax)

| Plan and billing | Revenue/mo | Stripe/mo | Cost, all R2 | Margin, all R2 | Cost, attachments on B2 | Margin, B2 |
| --- | --- | --- | --- | --- | --- | --- |
| 100 GB, $5 monthly | $5.00 | $0.48 | $1.68 | $2.84 | $0.80 | $3.72 |
| 100 GB, $48/year | $4.00 | $0.17 | $1.68 | $2.15 | $0.80 | $3.03 |
| 1 TB, $10 monthly | $10.00 | $0.66 | $15.18 | **−$5.84** | $7.05 | $2.29 |
| 1 TB, $96/year | $8.00 | $0.31 | $15.18 | **−$7.49** | $7.05 | $0.64 |
| 1 TB, $12 monthly | $12.00 | $0.74 | $15.18 | −$3.92 | $7.05 | $4.21 |

"All R2" includes ≈$0.08 of R2 operations. A typical 10 GB user costs about $0.25 (R2) or $0.17 (B2) in either plan, so actual margins depend mostly on fill rate. Support, refunds, chargebacks, VAT/sales tax and staff time are excluded.

### 4.5 Consumer prices for context (US, read November 6, 2026)

| Service | Plan | Price | Storage |
| --- | --- | --- | --- |
| [Obsidian Sync](https://obsidian.md/sync) | Standard / Plus | $4 / $8 per month annual ($5 / $10 monthly) | 1 GB / 10 GB, Plus upgradable to 100 GB (add-on price not listed); E2EE ([plans](https://obsidian.md/help/sync/plans): 5 MB / 200 MB max file) |
| [Google One](https://one.google.com/about/plans) | Basic / AI Plus / AI Pro | $1.99 / $9.99 / $19.99 per month | 100 GB / 2 TB / 5 TB |
| [iCloud+](https://www.apple.com/icloud/) | 50 GB / 200 GB / 2 TB / 6 TB / 12 TB | $0.99 / $2.99 / $9.99 / $29.99 / $59.99 per month | — |
| [Dropbox](https://www.dropbox.com/plans) | Plus | $9.99/month | 2 TB |
| [Proton Drive](https://proton.me/drive/pricing) | Drive Plus / Unlimited / Duo / Family | $4.99 / $12.99 / $19.99 / $29.99 per month (monthly) | 200 GB / 500 GB / 2 TB / 3 TB; E2EE |
| [Sync.com](https://www.sync.com/pricing-individual/) | Personal 1 TB / Solo 5 TB | $12 / $28 per month annual at regular price ($9 / $21 first-year promo) | E2EE |
| [Tresorit](https://tresorit.com/pricing/personal) | Lite / Essential / Pro | Prices not rendered to the fetcher | 50 GB / 1 TB / 4 TB |
| [Ente](https://ente.com/pricing) | 50 GB / 200 GB / 1 TB / 2 TB | $2.49 / $4.99 / $9.99 / $19.99 per month | E2EE; "3 replicas" |
| [Standard Notes](https://standardnotes.com/plans) | Productivity / Professional | $90 / $120 per year | none / 100 GB; E2EE |
| [Notion](https://www.notion.com/pricing) | Plus / Business | $10 / $20 per member per month | 5 GB per file upload |
| Logseq Sync | Via [Open Collective](https://opencollective.com/logseq) backers ($5/month) and sponsors ($15/month) | No official pricing page found; tier descriptions are truncated, so Sync inclusion is unconfirmed (secondary aggregators say $5/month) | — |

The market anchors are clear: about $2–5 for 100–200 GB and about $10 for 1–2 TB, with E2EE products (Ente, Proton, Sync.com) at the same level. Obsidian charges $8–10 for 10 GB because it sells sync of a notes vault, not bulk storage; Notolibra's 100 GB plan competes with that, its 1 TB plan with Ente and iCloud.

## 5. E2EE consequences for storage choice

- **No cross-user deduplication.** Each user's ciphertext is unique, so the provider stores every byte; price per TB applies to the whole plan.
- **Content addressing must use keyed hashes.** Name blobs by an HMAC of the plaintext (or ciphertext hash) under a per-vault key, so the same attachment uploaded twice in one vault dedupes, but the server cannot test whether a user holds a known file. Same-vault equality still leaks; accept or pad.
- **Ciphertext is incompressible**: compress before encrypting on the client, and do not pay for server-side compression features.
- **Minimum object sizes and durations interact with encryption overhead.** Many small encrypted chunks inflate bills where objects are billed at 64–128 KB minimums (Hetzner, AWS IA/Glacier IR, DigitalOcean cold) or 50 KB (Storj), and frequent snapshot replacement is penalised by 30–90-day minimums (R2 IA, Wasabi, Storj, cold classes). Keep small items in the log database, pack small blobs, and keep snapshots in a class with no minimum duration.
- **The server cannot inspect, scan or repair data**, so durability and accidental-deletion protection must come from the storage layer: versioning or object lock (B2, Hetzner, Wasabi, AWS) or R2 bucket locks, plus lifecycle rules for retention after cancellation.
- **Presigned URLs** let devices upload and download ciphertext directly; the server only authorises, so app-server bandwidth stays near zero. R2 and B2 document presigned GET and PUT (neither supports browser POST uploads, which a native app does not need); Hetzner's docs do not mention presigned URLs, so test them before relying on Hetzner.
- **Metadata still leaks**: object sizes, counts, timing and access patterns are visible to the provider. Padding sizes to buckets and batching uploads reduce this; that design belongs to the §10 "operational metadata boundaries" work.

## 6. Recommendation for Notolibra

1. **Launch on Cloudflare only.** Durable Objects per vault for the encrypted log, cursors, metadata and later the collaboration relay (hibernatable WebSockets, `eu` jurisdiction available); R2 Standard for snapshots, old log segments and attachments; presigned URLs for attachment transfer. Fixed cost is $5/month; a full 100 GB user costs about $1.70 including the hot layer.
2. **Before offering 1 TB, move attachment blobs to a ~$7/TB store.** Backblaze B2 is the default: published $6.95/TB, egress within 3× is free, no request fees, versioning and object lock, US and EU regions, and free egress to Cloudflare if reads ever go through a Worker. Hetzner (≈$7.11/TB, EU, cheap overage egress, but frequent 2026 price rises and a 64 KB minimum object) and OVHcloud One Zone (≈$7.55/TB, free egress, single zone) are the alternatives. iDrive e2 is cheaper at $6/TB but a smaller, less proven provider with an inconsistent egress statement.
3. **Keep the hot layer in Durable Objects even after the move.** It is the only option that is at once the ordered log, the per-vault transaction boundary and the WebSocket relay at $0.20/GB-month. D1 is 3.75× more per GB; Postgres hosts need a separate relay.
4. **Portability:** define one blob-store interface on S3 semantics (put by content-addressed key, ranged get, delete, presign GET/PUT, list by prefix) and avoid provider-only features in clients. Record each blob's backend in the vault's DO index so blobs can migrate in the background. Do not rely on S3 versioning in the protocol, because R2 and Garage lack it; implement history as immutable content-addressed objects plus the log.
5. **Revisit self-hosting** (Garage on three Hetzner SX65s, ≈$4.41/TB at full use) only once paid attachment storage is in the tens of terabytes and someone is available to run it.
6. **Price** with annual billing as the default to keep Stripe's fixed 30¢ from eating small plans. At $4–5/month for 100 GB and $10–12/month for 1 TB (with attachments off R2), every row in §4.4 is positive.
