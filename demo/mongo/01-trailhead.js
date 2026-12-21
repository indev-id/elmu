// Trailhead Outfitters' app data in MongoDB: product reviews, loyalty members and web sessions.
// Runs once, on the first start, as the root user.
const shop = db.getSiblingDB('trailhead')
let seed = 11
const rnd = () => (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648
const pick = (a) => a[Math.floor(rnd() * a.length)]
const day = (from, span) => new Date(Date.UTC(2025, 0, 1) + Math.floor(rnd() * span + from) * 86400000)

const skus = ['TN-RIDGE2', 'TN-RIDGE4', 'TN-SOLO', 'BP-DAY22', 'BP-TREK55', 'BP-TREK70', 'BP-HYD12', 'SB-ALP20', 'FW-HIKE-M', 'FW-HIKE-W', 'JK-RAIN-M', 'JK-RAIN-W', 'CK-STOVE', 'LT-HEAD400']
const first = ['Ayu', 'Bima', 'Chen', 'Dara', 'Eli', 'Farah', 'Gus', 'Hana', 'Ivo', 'June', 'Kai', 'Lena', 'Milo', 'Nia', 'Omar', 'Pia']

shop.loyalty_members.insertMany(Array.from({ length: 600 }, (_, i) => ({
  _id: i + 1,
  name: `${pick(first)} ${String.fromCharCode(65 + Math.floor(rnd() * 26))}.`,
  email: `member${i + 1}@example.com`,
  phone: `+1 555 01${String(i).padStart(2, '0').slice(-2)}`,
  tier: rnd() > .9 ? 'summit' : rnd() > .6 ? 'ridge' : 'base',
  pts: Math.floor(rnd() * 9000),
  home_store: pick(['Online', 'Boulder flagship', 'Portland', 'Salt Lake City']),
  joined: day(-600, 900),
  prefs: { newsletter: rnd() > .4, sms: rnd() > .8 },
})))

shop.reviews.insertMany(Array.from({ length: 1200 }, () => {
  const stars = Math.min(5, Math.max(1, Math.round(4.2 + (rnd() - .5) * 3.4)))
  return {
    sku: pick(skus), member_id: 1 + Math.floor(rnd() * 600), stars,
    title: stars >= 4 ? pick(['Love it', 'Worth every cent', 'Great on the trail', 'Light and tough']) : pick(['Not for me', 'Broke after a month', 'Runs small', 'Okay']),
    verified: rnd() > .2, helpful_votes: Math.floor(rnd() * 40), created: day(0, 700),
  }
}))

shop.web_sessions.insertMany(Array.from({ length: 3000 }, () => {
  const pages = 1 + Math.floor(rnd() * 12)
  return {
    started: day(300, 400), src: pick(['google', 'instagram', 'newsletter', 'direct', 'tiktok']), dev: pick(['mobile', 'mobile', 'desktop', 'tablet']),
    pv: pages, cart_adds: Math.floor(rnd() * Math.min(pages, 4)), converted: rnd() > .93, member_id: rnd() > .7 ? 1 + Math.floor(rnd() * 600) : null,
  }
}))
shop.reviews.createIndex({ sku: 1 })

// The login Elmu uses: it may only read this database.
db.getSiblingDB('admin').createUser({ user: 'elmu_reader', pwd: process.env.DEMO_READER_PASSWORD || 'try-elmu-demo', roles: [{ role: 'read', db: 'trailhead' }] })
