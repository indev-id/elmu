import type { Kind } from './api'

/**
 * Step by step: where each detail of the form lives in the provider's own console.
 * Text in `backticks` is shown as code. Kept short; the read-only login itself is shown under the steps.
 */
const SELF: Record<string, string[]> = {
  sql: [
    'Ask whoever runs the server for its address and port, or find them in your hosting panel.',
    'If Elmu runs in Docker on the same machine as the database, use `host.docker.internal` as the host, not `localhost`.',
    'Make a login just for Elmu with the commands below, connected as an admin. Elmu turns down logins that can change data.',
    'Make sure the server accepts connections from where Elmu runs, for example in a firewall or `pg_hba.conf`.',
  ],
  mongodb: [
    'Ask whoever runs MongoDB for its address and port, usually `27017`.',
    'If Elmu runs in Docker on the same machine, use `host.docker.internal` as the host, not `localhost`.',
    'Make a user just for Elmu with the commands below, in mongosh as an admin.',
  ],
  files: [
    'Ask your storage provider for its S3 endpoint and region.',
    'Create an access key that can only list and read files in this bucket.',
    'Copy the access key ID and the secret key. The secret is usually shown only once.',
  ],
}

export const GUIDES: Record<string, string[]> = {
  supabase: [
    'Open your project in the Supabase dashboard and click **Connect** at the top.',
    'Under **Session pooler**, copy the host and port. The database is `postgres`.',
    'Open the **SQL Editor** and run the commands below to make a login that can only read.',
    'With the session pooler, add your project ref to the user name, as in `elmu_reader.abcdefghij`.',
  ],
  neon: [
    'Open your project in the Neon console and click **Connect**.',
    'Pick the branch and database. The connection string shows the host, the database and the role.',
    'Make Elmu’s role with the commands below in the **SQL Editor**. Roles made in the console can write, so don’t use one of those.',
    'Neon asks for a long password: use at least 16 random characters.',
  ],
  'rds-postgres': [
    'In the AWS console, open **RDS**, then **Databases**, and click your database.',
    'On **Connectivity & security**, copy the **Endpoint** and **Port**.',
    'Check that Elmu can reach it: the database must be publicly accessible or in the same network as Elmu, and its security group must allow Elmu’s IP address on that port.',
    'Connect once as the master user and run the commands below.',
  ],
  'cloudsql-postgres': [
    'In the Google Cloud console, open **SQL** and click your instance.',
    'On **Overview**, copy the **Public IP address**. That is the host.',
    'Under **Connections**, then **Networking**, add Elmu’s IP address to **Authorized networks**.',
    'The database name is listed under **Databases**. Connect once as `postgres` and run the commands below.',
  ],
  'azure-postgres': [
    'In the Azure portal, open your flexible server.',
    'On **Overview**, copy the **Server name**. That is the host.',
    'Under **Networking**, add a firewall rule for Elmu’s IP address.',
    'Connect once as the admin user and run the commands below.',
  ],
  timescale: [
    'In Timescale Console, open your service.',
    'Its connection details show the host, port, database (usually `tsdb`) and user. The port is often not 5432, so copy it too.',
    'Connect once as `tsdbadmin` and run the commands below.',
  ],
  atlas: [
    'In Atlas, open **Clusters**, click **Connect**, then **Drivers**.',
    'In the connection string, the host is the part after `@` and before the next `/`, such as `cluster0.abcde.mongodb.net`.',
    'Under **Database Access**, add a database user with the built-in role **Only read any database**, or a read role on one database.',
    'Under **Network Access**, add Elmu’s IP address.',
  ],
  s3: [
    'In the AWS console, open **IAM**, then **Policies**, and create a policy from the JSON below.',
    'Under **Users**, create a user for Elmu and attach only that policy.',
    'Open the user, then **Security credentials**, and create an access key. Copy the access key ID and the secret. AWS shows the secret only once.',
    'The region is on the bucket’s **Properties** tab, such as `eu-west-1`.',
  ],
  r2: [
    'In the Cloudflare dashboard, open **R2**. Your **Account ID** is shown on the overview page.',
    'Click **Manage API tokens** and create an API token with the **Object Read only** permission, applied to this bucket only.',
    'Copy the **Access Key ID** and **Secret Access Key**. Cloudflare shows the secret only once.',
  ],
  gcs: [
    'In the Google Cloud console, create a service account for Elmu and give it the **Storage Object Viewer** role on this bucket.',
    'Open **Cloud Storage**, then **Settings**, then **Interoperability**.',
    'Under **Access keys for service accounts**, create a key for that service account. Copy the access key and the secret.',
  ],
  spaces: [
    'In the DigitalOcean control panel, open **Spaces Object Storage**, then **Access Keys**.',
    'Create a key with limited access: read-only, to this bucket only.',
    'Copy the access key and the secret. The region is in the bucket’s address, such as `nyc3`.',
  ],
  b2: [
    'In Backblaze, open **Application Keys** and click **Add a New Application Key**.',
    'Allow access to this bucket only, with **Read Only** access.',
    'Copy the **keyID** as the access key ID and the **applicationKey** as the secret. Backblaze shows it only once.',
    'The bucket list shows its endpoint, such as `s3.us-west-004.backblazeb2.com`. The region is the middle part: `us-west-004`.',
  ],
  wasabi: [
    'In the Wasabi console, create a sub-user for Elmu with the **WasabiReadOnlyAccess** policy, or a policy for this bucket only.',
    'Under **Access Keys**, create a key for that user and copy the access key and the secret.',
    'The region is shown next to the bucket in the bucket list.',
  ],
  minio: [
    'In the MinIO console, open **Identity**, then **Users**, and create a user for Elmu with the `readonly` policy.',
    'Or from the command line: `mc admin user add` and `mc admin policy attach myminio readonly --user elmu-reader`.',
    'The user name is the access key ID and the password is the secret. The host is your MinIO address, often on port `9000`.',
  ],
}
GUIDES['rds-mysql'] = GUIDES['rds-postgres']!
GUIDES['cloudsql-mysql'] = GUIDES['cloudsql-postgres']!.map((s) => s.replace('`postgres`', '`root`'))
GUIDES['azure-mysql'] = GUIDES['azure-postgres']!

export const guideFor = (brand: string, kind: Kind) => GUIDES[brand] ?? (kind === 'postgres' || kind === 'mysql' ? SELF.sql!.map((s) => kind === 'mysql' ? s.replace(' or `pg_hba.conf`', '') : s) : SELF[kind] ?? [])
