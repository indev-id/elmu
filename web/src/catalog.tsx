import { NAME } from './brand'
import postgres from './logos/postgres.svg?raw'
import mysql from './logos/mysql.svg?raw'
import mariadb from './logos/mariadb.svg?raw'
import mongodb from './logos/mongodb.svg?raw'
import supabase from './logos/supabase.svg?raw'
import neon from './logos/neon.svg?raw'
import googlecloud from './logos/googlecloud.svg?raw'
import timescale from './logos/timescale.svg?raw'
import cloudflare from './logos/cloudflare.svg?raw'
import gcs from './logos/googlecloudstorage.svg?raw'
import minio from './logos/minio.svg?raw'
import digitalocean from './logos/digitalocean.svg?raw'
import backblaze from './logos/backblaze.svg?raw'
import wasabi from './logos/wasabi.svg?raw'
import firebase from './logos/firebase.svg?raw'
import elasticsearch from './logos/elasticsearch.svg?raw'
import bigquery from './logos/googlebigquery.svg?raw'
import snowflake from './logos/snowflake.svg?raw'
import clickhouse from './logos/clickhouse.svg?raw'
import databricks from './logos/databricks.svg?raw'
import cockroach from './logos/cockroachlabs.svg?raw'
import sheets from './logos/googlesheets.svg?raw'
import s3 from './logos/amazons3.svg?raw'
import rds from './logos/amazonrds.svg?raw'
import dynamodb from './logos/amazondynamodb.svg?raw'
import redshift from './logos/amazonredshift.svg?raw'
import azure from './logos/azure.svg?raw'
import sqlserver from './logos/sqlserver.svg?raw'
import oracle from './logos/oracle.svg?raw'
import type { Kind } from './api'
import { Brand as Mark, Icon, packed, type IconName } from './ui'

export type Group = 'databases' | 'hosted' | 'nosql' | 'files' | 'warehouses'
export const GROUPS: [Group, string, string][] = [
  ['databases', 'Databases', 'Servers you run yourself'],
  ['hosted', 'Hosted databases', 'The same engines, run by a cloud'],
  ['nosql', 'NoSQL', 'Collections of documents'],
  ['files', 'Files and storage', 'CSV, Parquet, JSON, Excel and documents in a bucket'],
  ['warehouses', 'Warehouses', 'Large stores of data for analysis'],
]

export type Tls = 'prefer' | 'require' | 'verify'
/** What a brand needs asked, beyond what its kind always asks. */
export type BrandDef = {
  id: string; name: string; sub: string; group: Group | 'practice'; kind?: Kind | 'sample'; soon?: boolean
  logo?: string; icon?: IconName; tile?: [string, string]; words?: string
  port?: number; tls?: Tls; srv?: boolean; host?: string
  /** Files: the endpoint follows from the region or an account ID, so neither the host nor the port is asked. */
  endpoint?: (region: string, account: string) => string; region?: string; regionHint?: string; account?: string
  hostHint?: string; tip?: string
}

export const BRANDS: BrandDef[] = [
  { id: 'sample', name: 'Sample data', sub: 'A made-up coffee company', group: 'practice', kind: 'sample', words: 'demo try example' },

  { id: 'postgres', name: 'PostgreSQL', sub: 'Postgres 12 or later', group: 'databases', kind: 'postgres', logo: postgres, port: 5432, words: 'postgresql pg' },
  { id: 'mysql', name: 'MySQL', sub: 'MySQL 8 or later', group: 'databases', kind: 'mysql', logo: mysql, port: 3306 },
  { id: 'mariadb', name: 'MariaDB', sub: 'MariaDB 10.5 or later', group: 'databases', kind: 'mysql', logo: mariadb, port: 3306, words: 'mysql' },
  { id: 'sqlserver', name: 'SQL Server', sub: 'SQL Server 2016 or later', group: 'databases', kind: 'sqlserver', logo: sqlserver, port: 1433, tls: 'require', words: 'mssql microsoft azure sql t-sql' },
  { id: 'oracle', name: 'Oracle', sub: 'Oracle Database', group: 'databases', soon: true, logo: oracle },

  { id: 'supabase', name: 'Supabase', sub: 'Postgres', group: 'hosted', kind: 'postgres', logo: supabase, port: 5432, tls: 'require', hostHint: 'e.g. db.abcdefghij.supabase.co',
    tip: 'In Supabase, open Connect and copy the host of the direct connection or the session pooler.' },
  { id: 'neon', name: 'Neon', sub: 'Serverless Postgres', group: 'hosted', kind: 'postgres', logo: neon, port: 5432, tls: 'verify', hostHint: 'e.g. ep-quiet-sun-123456.eu-central-1.aws.neon.tech',
    tip: `In Neon, open Connect and copy the host. Use a role made only for ${NAME}.` },
  { id: 'rds-postgres', name: 'Amazon RDS', sub: 'PostgreSQL or Aurora', group: 'hosted', kind: 'postgres', logo: rds, port: 5432, tls: 'require', words: 'aws aurora postgres',
    hostHint: 'e.g. mydb.abc123.us-east-1.rds.amazonaws.com', tip: `The endpoint is on the database’s Connectivity tab. Its security group must let ${NAME} in.` },
  { id: 'rds-mysql', name: 'Amazon RDS', sub: 'MySQL, MariaDB or Aurora', group: 'hosted', kind: 'mysql', logo: rds, port: 3306, tls: 'require', words: 'aws aurora mysql mariadb',
    hostHint: 'e.g. mydb.abc123.us-east-1.rds.amazonaws.com', tip: `The endpoint is on the database’s Connectivity tab. Its security group must let ${NAME} in.` },
  { id: 'cloudsql-postgres', name: 'Google Cloud SQL', sub: 'PostgreSQL', group: 'hosted', kind: 'postgres', logo: googlecloud, port: 5432, tls: 'require', words: 'gcp',
    tip: `Use the instance’s public IP, and add ${NAME}’s address to its authorised networks.` },
  { id: 'cloudsql-mysql', name: 'Google Cloud SQL', sub: 'MySQL', group: 'hosted', kind: 'mysql', logo: googlecloud, port: 3306, tls: 'require', words: 'gcp',
    tip: `Use the instance’s public IP, and add ${NAME}’s address to its authorised networks.` },
  { id: 'azure-postgres', name: 'Azure Database', sub: 'PostgreSQL', group: 'hosted', kind: 'postgres', logo: azure, port: 5432, tls: 'require', words: 'microsoft flexible server',
    hostHint: 'e.g. mydb.postgres.database.azure.com' },
  { id: 'azure-mysql', name: 'Azure Database', sub: 'MySQL', group: 'hosted', kind: 'mysql', logo: azure, port: 3306, tls: 'require', words: 'microsoft flexible server',
    hostHint: 'e.g. mydb.mysql.database.azure.com' },
  { id: 'azure-sql', name: 'Azure SQL', sub: 'Database or Managed Instance', group: 'hosted', kind: 'sqlserver', logo: azure, port: 1433, tls: 'verify', words: 'microsoft sql server mssql',
    hostHint: 'e.g. myserver.database.windows.net' },
  { id: 'rds-sqlserver', name: 'Amazon RDS', sub: 'SQL Server', group: 'hosted', kind: 'sqlserver', logo: rds, port: 1433, tls: 'require', words: 'aws microsoft mssql',
    hostHint: 'e.g. mydb.abc123.us-east-1.rds.amazonaws.com' },
  { id: 'timescale', name: 'Timescale', sub: 'Postgres for time series', group: 'hosted', kind: 'postgres', logo: timescale, port: 5432, tls: 'require', words: 'tigerdata' },
  { id: 'cockroach', name: 'CockroachDB', sub: 'Distributed SQL', group: 'hosted', soon: true, logo: cockroach },

  { id: 'mongodb', name: 'MongoDB', sub: 'MongoDB 5 or later', group: 'nosql', kind: 'mongodb', logo: mongodb, port: 27017, words: 'mongo document' },
  { id: 'atlas', name: 'MongoDB Atlas', sub: 'Hosted MongoDB', group: 'nosql', kind: 'mongodb', logo: mongodb, srv: true, tls: 'verify', words: 'mongo cloud',
    hostHint: 'e.g. cluster0.abcde.mongodb.net', tip: 'In Atlas, choose Connect, then Drivers. The host is the part after the @ in the connection string.' },
  { id: 'dynamodb', name: 'DynamoDB', sub: 'Amazon', group: 'nosql', soon: true, logo: dynamodb, words: 'aws' },
  { id: 'firestore', name: 'Firestore', sub: 'Firebase', group: 'nosql', soon: true, logo: firebase, words: 'google' },
  { id: 'elasticsearch', name: 'Elasticsearch', sub: 'Or OpenSearch', group: 'nosql', soon: true, logo: elasticsearch, words: 'opensearch search' },

  { id: 's3', name: 'Amazon S3', sub: 'Buckets on AWS', group: 'files', kind: 'files', logo: s3, tls: 'verify', region: 'us-east-1', regionHint: 'e.g. eu-west-1',
    endpoint: (r) => `s3.${r || 'us-east-1'}.amazonaws.com`, words: 'aws bucket csv excel' },
  { id: 'r2', name: 'Cloudflare R2', sub: 'S3-compatible', group: 'files', kind: 'files', logo: cloudflare, tls: 'verify', region: 'auto', account: '',
    endpoint: (_, a) => `${a || 'ACCOUNT_ID'}.r2.cloudflarestorage.com`, tip: 'Make an R2 API token with Object Read only. Its access key ID and secret go below.' },
  { id: 'gcs', name: 'Google Cloud Storage', sub: 'Through HMAC keys', group: 'files', kind: 'files', logo: gcs, tls: 'verify', region: 'auto',
    endpoint: () => 'storage.googleapis.com', words: 'gcp bucket', tip: 'In Cloud Storage settings, open Interoperability and create an HMAC key for a service account that can only view objects.' },
  { id: 'spaces', name: 'DigitalOcean Spaces', sub: 'S3-compatible', group: 'files', kind: 'files', logo: digitalocean, tls: 'verify', region: 'nyc3', regionHint: 'e.g. nyc3 or ams3',
    endpoint: (r) => `${r || 'nyc3'}.digitaloceanspaces.com` },
  { id: 'b2', name: 'Backblaze B2', sub: 'S3-compatible', group: 'files', kind: 'files', logo: backblaze, tls: 'verify', region: 'us-west-004', regionHint: 'e.g. us-west-004',
    endpoint: (r) => `s3.${r || 'us-west-004'}.backblazeb2.com`, tip: 'Use an application key that can only read files in this bucket.' },
  { id: 'wasabi', name: 'Wasabi', sub: 'S3-compatible', group: 'files', kind: 'files', logo: wasabi, tls: 'verify', region: 'us-east-1', regionHint: 'e.g. eu-central-1',
    endpoint: (r) => `s3.${r || 'us-east-1'}.wasabisys.com` },
  { id: 'minio', name: 'MinIO', sub: 'Self-hosted storage', group: 'files', kind: 'files', logo: minio, port: 9000, tls: 'prefer', region: 'us-east-1', hostHint: 'e.g. minio.internal' },
  { id: 's3-other', name: 'Other storage', sub: 'Any S3-compatible API', group: 'files', kind: 'files', icon: 'bucket', port: 443, tls: 'verify', region: 'us-east-1', hostHint: 'e.g. storage.example.com', words: 'ceph seaweedfs garage' },
  { id: 'sheets', name: 'Google Sheets', sub: 'Spreadsheets', group: 'files', soon: true, logo: sheets },

  { id: 'bigquery', name: 'BigQuery', sub: 'Google Cloud', group: 'warehouses', kind: 'bigquery', logo: bigquery, tls: 'verify', words: 'gcp google warehouse' },
  { id: 'snowflake', name: 'Snowflake', sub: 'Data cloud', group: 'warehouses', soon: true, logo: snowflake },
  { id: 'clickhouse', name: 'ClickHouse', sub: 'Analytics database', group: 'warehouses', soon: true, logo: clickhouse },
  { id: 'redshift', name: 'Redshift', sub: 'Amazon', group: 'warehouses', soon: true, logo: redshift, words: 'aws' },
  { id: 'databricks', name: 'Databricks', sub: 'Lakehouse', group: 'warehouses', soon: true, logo: databricks },
]

const FALLBACK: Record<string, string> = { postgres: 'postgres', mysql: 'mysql', sqlserver: 'sqlserver', bigquery: 'bigquery', mongodb: 'mongodb', files: 's3-other' }
export const brandOf = (brand: string | undefined, kind: Kind) => BRANDS.find((b) => b.id === brand) ?? BRANDS.find((b) => b.id === FALLBACK[kind])!
export const brandLabel = (b: BrandDef) => b.group === 'hosted' || b.id === 'atlas' ? `${b.name} · ${b.sub}` : b.name

// Inlined, so a logo can follow the theme. These are our own files, never user content.
/** A source's own logo if an admin uploaded one, otherwise its brand's. */
export function SourceLogo({ s, size }: { s: { brand: string; kind: Kind; logo?: string }; size?: 'big' }) {
  if (s.logo?.startsWith('data:image/')) return <span className={`logo custom${size ? ` ${size}` : ''}`} aria-hidden><img src={s.logo} alt="" /></span>
  return <BrandLogo of={brandOf(s.brand, s.kind)} size={size} />
}

/** Fits any image the browser can open into a small square, keeping all of it, and returns it as a data: URL. */
export async function squareLogo(file: File): Promise<string> {
  const url = URL.createObjectURL(file)
  try {
    const img = new Image()
    img.src = url
    await img.decode()
    const side = 160
    const c = document.createElement('canvas')
    c.width = c.height = side
    const scale = Math.min(side / img.naturalWidth, side / img.naturalHeight)
    const w = img.naturalWidth * scale, h = img.naturalHeight * scale
    c.getContext('2d')!.drawImage(img, (side - w) / 2, (side - h) / 2, w, h)
    return packed(c)
  } catch { throw new Error(`That file is not an image ${NAME} can read.`) }
  finally { URL.revokeObjectURL(url) }
}

export function BrandLogo({ of, size }: { of: BrandDef; size?: 'big' }) {
  const cls = size ? `logo ${size}` : 'logo'
  if (of.kind === 'sample') return <span className={cls} aria-hidden><Mark art="mark" size={size ? 22 : 18} /></span>
  if (of.logo) return <span className={cls} aria-hidden dangerouslySetInnerHTML={{ __html: of.logo }} />
  if (of.icon) return <span className={`${cls} plainicon`} aria-hidden><Icon name={of.icon} size={size ? 22 : 18} /></span>
  const [color, text] = of.tile ?? ['#7a6e8f', of.name.slice(0, 2)]
  return <span className={`${cls} swatch`} aria-hidden style={{ background: color }}><b>{text}</b></span>
}
