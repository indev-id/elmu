-- People who sign in through the company's identity provider may have no password here.
alter table users alter column password_hash drop not null;
-- The provider's issuer and its id for the person, so a changed email at the provider still finds them.
alter table users add column sso_subject text unique;
